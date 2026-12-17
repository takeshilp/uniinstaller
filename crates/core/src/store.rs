//! The protected store: `<ProgramData>\uniinstaller\<user SID>`, created with an exact admin-only DACL. An elevated process changes the
//! system only through operations kept there (docs/elevation.md); the checks here are pure functions over a synthetic security report so
//! that every row can be tested without touching the real system.
// shortcut: manifests in the store are readable by their user (read and execute for the SID), including HKLM backups and service
// security descriptors in clear text (extends "Secrets at rest"); upgrade with DPAPI or an admin-only read once a helper serves history.
// shortcut: the sandbox store `<root>\pstore` has no DACL; the DACL is proven on temp dirs (unit tests) and in the lab.
// shortcut: the environment check covers SystemRoot, windir, SystemDrive, ProgramData, ALLUSERSPROFILE, PUBLIC and the six Program Files names
// (`PF_VARS`); the per-user names (USERPROFILE, APPDATA, LOCALAPPDATA, TEMP) are not checked because folder redirection moves them legitimately,
// and machine-wide text is judged without them (`expand.rs`). Widen the list if a measurement shows another variable moving a known folder.
use crate::env::{CURRENT_VERSION, Env, PROFILE_LIST, known_folder};
use crate::model::{Hive, RegPath, View};
use crate::paths::{REPARSE_ATTR, norm};
use crate::{Error, Result, elevation, registry};
use crate::wide;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::UI::Shell::FOLDERID_ProgramData;
use windows::core::{BOOL, PCWSTR};

pub const ROOT: &str = "uniinstaller";
/// The sandbox's stand-in: `<sandbox root>\pstore`, no DACL.
pub const SANDBOX_DIR: &str = "pstore";
pub const ENV_OVERRIDDEN: &str = "a system environment variable is overridden";
pub const DEBUG_NO_STORE: &str = "debug build: the protected store is created only by release builds";
pub(crate) const SY: &str = "S-1-5-18";
pub(crate) const BA: &str = "S-1-5-32-544";
pub(crate) const OW: &str = "S-1-3-4";
pub(crate) const TI: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const FA: u32 = 0x001F_01FF;
const RX: u32 = 0x0012_00A9;
/// DELETE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER, GENERIC_ALL: what lets a SID remove or re-permission a folder it is not supposed to own.
pub(crate) const PARENT_DANGER: u32 = 0x100D_0040;

/// Owner BA; SYSTEM and Administrators full control, OWNER RIGHTS read and execute (so the owner gets no implicit WRITE_DAC), inherited
/// by everything below, no inheritance from the parent.
pub fn root_sddl() -> String {
    "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;OW)".into()
}

/// The same plus read and execute for the user, so the user's own history is readable without a prompt.
pub fn user_sddl(sid: &str) -> String {
    format!("{}(A;OICI;0x1200a9;;;{sid})", root_sddl())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ace {
    pub kind: u8,
    pub flags: u8,
    pub mask: u32,
    pub sid: String,
}

#[derive(Debug, Clone)]
pub struct SdReport {
    pub owner: String,
    pub protected: bool,
    pub aces: Vec<Ace>,
}

fn ace(sid: &str, mask: u32) -> Ace {
    Ace { kind: 0, flags: 3, mask, sid: sid.into() }
}

/// What our own folders must carry, nothing more: sorted, every ACE allowed and `OI|CI`.
pub fn expected_aces(sid: Option<&str>) -> Vec<Ace> {
    let mut v = vec![ace(SY, FA), ace(BA, FA), ace(OW, RX)];
    v.extend(sid.map(|s| ace(s, RX)));
    v.sort();
    v
}

/// Owner, protected flag and every ACE of a file system object (the DACL as stored, not as SDDL text prints it).
pub fn sd_report(path: &Path) -> Result<SdReport> {
    let name = wide(path.as_os_str());
    let (mut owner, mut dacl, mut psd) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: `name` is NUL-terminated; the descriptor is freed with LocalFree below, and the owner and DACL pointers point into it.
    unsafe {
        GetNamedSecurityInfoW(PCWSTR(name.as_ptr()), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, Some(&mut owner as *mut _), None, Some(&mut dacl as *mut _), None, &mut psd)
            .ok()
            .map_err(|e| Error(format!("cannot read the permissions: {e}")))?;
        let r = read_report(owner, dacl, psd);
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        r
    }
}

/// The same for an open file handle (`GetSecurityInfo`): what the file holds now, not what a path names a moment later. The handle needs READ_CONTROL.
pub fn sd_report_handle(h: &std::fs::File) -> Result<SdReport> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::Authorization::GetSecurityInfo;
    let (mut owner, mut dacl, mut psd) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
    // SAFETY: the handle is open for the whole call; the descriptor is freed with LocalFree below, and the owner and DACL pointers point into it.
    unsafe {
        GetSecurityInfo(HANDLE(h.as_raw_handle()), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, Some(&mut owner as *mut _), None, Some(&mut dacl as *mut _), None, Some(&mut psd))
            .ok()
            .map_err(|e| Error(format!("cannot read the permissions: {e}")))?;
        let r = read_report(owner, dacl, psd);
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        r
    }
}

/// # Safety
/// `owner` and `dacl` point into the live descriptor `psd`.
unsafe fn read_report(owner: PSID, dacl: *mut ACL, psd: PSECURITY_DESCRIPTOR) -> Result<SdReport> {
    unsafe {
        let owner = elevation::sid_string(owner)?;
        if dacl.is_null() {
            return Err(Error("it has no DACL".into())); // a null DACL grants everyone everything
        }
        let (mut control, mut rev) = (0u16, 0u32);
        GetSecurityDescriptorControl(psd, &mut control, &mut rev)?;
        let mut aces = Vec::new();
        for i in 0..(*dacl).AceCount as u32 {
            let mut p = std::ptr::null_mut();
            GetAce(dacl, i, &mut p)?;
            let h = *(p as *const ACE_HEADER);
            // Types 0 (allowed) and 1 (denied) share the layout {header, mask, SID}; anything else is recorded by type alone and refused later.
            let (mask, sid) = if h.AceType <= 1 {
                let a = p as *const ACCESS_ALLOWED_ACE;
                ((*a).Mask, elevation::sid_string(PSID(std::ptr::addr_of!((*a).SidStart) as *mut _))?)
            } else {
                (0, String::new())
            };
            aces.push(Ace { kind: h.AceType, flags: h.AceFlags & 0x1F, mask, sid });
        }
        Ok(SdReport { owner, protected: control & SE_DACL_PROTECTED.0 != 0, aces })
    }
}

/// The report of an SDDL text (tests only): the same `read_report` the real paths go through, so a measured descriptor is a fixture.
#[cfg(test)]
pub(crate) fn report_from_sddl(sddl: &str) -> SdReport {
    use windows::Win32::Security::{GetSecurityDescriptorDacl, GetSecurityDescriptorOwner};
    let text = wide(sddl);
    let mut psd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `text` is NUL-terminated; the descriptor is freed with LocalFree after the report is built, and the owner and DACL point into it.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(text.as_ptr()), SDDL_REVISION_1, &mut psd, None).unwrap();
        let (mut owner, mut defaulted) = (PSID::default(), BOOL(0));
        GetSecurityDescriptorOwner(psd, &mut owner, &mut defaulted).unwrap();
        let (mut present, mut dacl) = (BOOL(0), std::ptr::null_mut::<ACL>());
        GetSecurityDescriptorDacl(psd, &mut present, &mut dacl, &mut defaulted).unwrap();
        let r = read_report(owner, if present.as_bool() { dacl } else { std::ptr::null_mut() }, psd).unwrap();
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        r
    }
}

/// Our own folder (`uniinstaller` or `uniinstaller\<sid>`): owned by Administrators, no inheritance from the parent, and exactly the ACEs
/// `expected_aces` lists. A pure comparison: an extra ACE of any kind, inherit-only ones included, is refused.
pub fn check_store_dir(r: &SdReport, sid: Option<&str>) -> Result<()> {
    if r.owner != BA {
        return Err(Error(format!("owned by {}", r.owner)));
    }
    if !r.protected {
        return Err(Error("inherits permissions from its parent".into()));
    }
    let mut have = r.aces.clone();
    have.sort();
    if have != expected_aces(sid) {
        return Err(Error("unexpected permissions".into()));
    }
    Ok(())
}

/// `ProgramData`, which we do not own: its owner must be SYSTEM, Administrators or TrustedInstaller, and no one else may delete it,
/// re-permission it or take it over. Inherit-only ACEs (they apply to children) and deny ACEs are not a way in.
pub fn check_parent(r: &SdReport) -> Result<()> {
    if ![SY, BA, TI].contains(&r.owner.as_str()) {
        return Err(Error(format!("owned by {}", r.owner)));
    }
    for a in &r.aces {
        match a.kind {
            1 => {}
            0 if a.flags & 8 != 0 || [SY, BA, TI].contains(&a.sid.as_str()) => {}
            0 if a.mask & PARENT_DANGER != 0 => return Err(Error(format!("{} may delete or re-permission it", a.sid))),
            0 => {}
            k => return Err(Error(format!("unexpected ACE type {k}"))),
        }
    }
    Ok(())
}

/// A plain folder (no link of any kind) that passes `check_store_dir`.
pub fn check_dir(path: &Path, sid: Option<&str>) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && m.file_attributes() & REPARSE_ATTR == 0 => {}
        _ => return Err(Error("not a plain folder".into())),
    }
    check_store_dir(&sd_report(path)?, sid)
}

/// `%SystemDrive%` (any case) in a registry path value.
pub(crate) fn expand(raw: &str, drive: &str) -> std::result::Result<String, String> {
    let (mut out, mut rest) = (String::new(), raw);
    while let Some(i) = rest.to_ascii_lowercase().find("%systemdrive%") {
        out.push_str(&rest[..i]);
        out.push_str(drive);
        rest = &rest[i + "%systemdrive%".len()..];
    }
    out.push_str(rest);
    if out.contains('%') { Err(format!("cannot resolve {raw}")) } else { Ok(out) }
}

fn same_text(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// The Program Files variables and the HKLM `...\CurrentVersion` value that holds each one's folder (64-bit view, raw).
pub const PF_VARS: [(&str, &str); 6] = [
    ("ProgramFiles", "ProgramFilesDir"),
    ("ProgramFiles(x86)", "ProgramFilesDir (x86)"),
    ("ProgramW6432", "ProgramW6432Dir"),
    ("CommonProgramFiles", "CommonFilesDir"),
    ("CommonProgramFiles(x86)", "CommonFilesDir (x86)"),
    ("CommonProgramW6432", "CommonW6432Dir"),
];

/// The first system environment variable that does not agree with what Windows itself says (`windows_dir` from
/// `GetSystemWindowsDirectoryW`, the raw `ProgramData` and `Public` values of HKLM `ProfileList`, and the raw values of `PF_VARS` as
/// `(variable, value or None when the registry has none)`). A user can set these in `HKCU\Environment`; they move `FOLDERID_ProgramData`,
/// `FOLDERID_PublicDesktop` and every expansion of `%ProgramFiles%` and its kin in an elevated process. An absent variable is skipped; a
/// registry value that is absent while its variable is set is a mismatch.
pub fn env_mismatch(get: &dyn Fn(&str) -> Option<String>, windows_dir: &str, program_data_raw: &str, public_raw: &str, pf_raw: &[(&str, Option<String>)]) -> Option<String> {
    let drive = match windows_dir.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => &windows_dir[..2],
        _ => return Some("the Windows folder has no drive letter".into()),
    };
    let pd = expand(program_data_raw, drive);
    let public = expand(public_raw, drive);
    let mut pairs: Vec<(&str, std::result::Result<String, String>)> = vec![
        ("SystemRoot", Ok(windows_dir.to_string())),
        ("windir", Ok(windows_dir.to_string())),
        ("SystemDrive", Ok(drive.to_string())),
        ("ProgramData", pd.clone()),
        ("ALLUSERSPROFILE", pd),
        ("PUBLIC", public),
    ];
    for (var, raw) in pf_raw {
        pairs.push((var, raw.as_deref().ok_or_else(|| "the registry has no value for it".to_string()).and_then(|r| expand(r, drive))));
    }
    for (var, want) in pairs {
        let Some(got) = get(var) else { continue };
        match want {
            Err(e) => return Some(format!("{var}: {e}")),
            Ok(want) if !same_text(&got, &want) => return Some(format!("{var}={got}, expected {want}")),
            Ok(_) => {}
        }
    }
    None
}

/// The checks of `system_env_check` plus the expanded ProgramData value, which `open` compares with the known folder.
fn system_env() -> Result<String> {
    let mut buf = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(Error("cannot read the Windows folder".into()));
    }
    let windows_dir = String::from_utf16_lossy(&buf[..n]);
    let k = registry::open(&RegPath::new(Hive::Hklm, View::V64, PROFILE_LIST), winreg::enums::KEY_READ)?;
    let raw = |name: &str| registry::read_string(&k, name, false).ok_or_else(|| Error(format!("ProfileList has no {name} value")));
    let (pd, public) = (raw("ProgramData")?, raw("Public")?);
    let cv = registry::open(&RegPath::new(Hive::Hklm, View::V64, CURRENT_VERSION), winreg::enums::KEY_READ)?;
    let pf: Vec<(&str, Option<String>)> = PF_VARS.iter().map(|(var, value)| (*var, registry::read_string(&cv, value, false))).collect();
    if let Some(m) = env_mismatch(&|v| std::env::var(v).ok(), &windows_dir, &pd, &public, &pf) {
        return Err(Error(format!("{ENV_OVERRIDDEN}: {m}")));
    }
    expand(&pd, &windows_dir[..2]).map_err(Error)
}

/// Read-only: the system environment variables agree with the registry and the Windows folder. Every process that writes to the protected
/// store runs this first; while the trust root is the per-user install folder it is defence in depth, with a per-machine install it is a boundary.
pub fn system_env_check() -> Result<()> {
    system_env().map(drop)
}

/// Creates `path` (one level) with the security descriptor given as SDDL. Fails with 183 when it exists.
pub fn create_secured(path: &Path, sddl: &str) -> Result<()> {
    let (w_path, w_sddl) = (wide(path.as_os_str()), wide(std::ffi::OsStr::new(sddl)));
    let mut psd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: both buffers are NUL-terminated and outlive the calls; the descriptor is freed on every path.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(w_sddl.as_ptr()), SDDL_REVISION_1, &mut psd, None)?;
        let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: psd.0, bInheritHandle: BOOL(0) };
        let r = CreateDirectoryW(PCWSTR(w_path.as_ptr()), Some(&sa));
        let _ = LocalFree(Some(HLOCAL(psd.0)));
        r.map_err(|e| Error(format!("cannot create {}: {e}", path.display())))
    }
}

/// Where the store of this user lives. Sandbox: `<root>\pstore`; the real system: `<ProgramData>\uniinstaller\<user SID>`.
pub fn dir(env: &Env) -> Result<PathBuf> {
    if env.sandbox {
        let root = env.data_dir.parent().ok_or_else(|| Error("the sandbox data folder has no parent".into()))?;
        return Ok(root.join(SANDBOX_DIR));
    }
    let pd = known_folder(&FOLDERID_ProgramData).ok_or_else(|| Error("the ProgramData folder could not be resolved".into()))?;
    Ok(pd.join(ROOT).join(elevation::user_sid()?))
}

/// The same environment on the protected store, for reading. Creates and checks nothing: whatever is in the folder is shown, and every
/// write goes through `open`.
pub fn reader(env: &Env) -> Result<Env> {
    Ok(Env { data_dir: dir(env)?, protected: false, ..env.clone() })
}

/// Ensures the store exists and passes its checks; the returned environment is the one that may write.
pub fn open(env: &Env) -> Result<Env> {
    if env.protected {
        return Ok(env.clone());
    }
    let data_dir = if env.sandbox {
        let d = dir(env)?;
        std::fs::create_dir_all(&d)?;
        d
    } else {
        open_system()?
    };
    let mut out = Env { data_dir: data_dir.clone(), protected: true, ..env.clone() };
    if !out.folders.protected_trees.iter().any(|t| norm(t) == norm(&data_dir)) {
        out.folders.protected_trees.push(data_dir);
    }
    Ok(out)
}

/// The store that is not this process's own, read for the history and for operations that live there. In a user session it is the
/// protected store (read only: its operations need administrator rights), in an elevated one it is the user store (read only: the core refuses
/// to change it). `env` is None when it cannot be located. docs/elevation.md.
#[derive(Clone)]
pub struct Other {
    pub env: Option<Env>,
    pub protected: bool,
}

/// A read-only second location for plain history and reports. Unlike `stores` this never
/// attempts to create or open a writable protected store, even from an elevated process.
pub fn other_reader(base: &Env) -> Other {
    Other { env: reader(base).ok(), protected: true }
}

/// The own store and the other one. An elevated process on the real system works only on the protected store; if that cannot be opened it
/// keeps the user store, where the core refuses every change, and reports why.
pub fn stores(base: Env) -> (Env, Other, Option<String>) {
    if !base.sandbox && elevation::is_elevated() {
        return match open(&base) {
            Ok(own) => (own, Other { env: Some(base), protected: false }, None),
            Err(e) => (base, Other { env: None, protected: false }, Some(e.0)),
        };
    }
    let other = other_reader(&base);
    (base, other, None)
}

fn open_system() -> Result<PathBuf> {
    // The store is created by release builds only: `tauri dev` and tests never write under the real ProgramData.
    if cfg!(debug_assertions) {
        return Err(Error(DEBUG_NO_STORE.into()));
    }
    let want = system_env()?;
    let pd = known_folder(&FOLDERID_ProgramData).ok_or_else(|| Error("the ProgramData folder could not be resolved".into()))?;
    if norm(&pd) != norm(Path::new(&want)) {
        return Err(Error(format!("{ENV_OVERRIDDEN}: the ProgramData folder is {}, expected {want}", pd.display())));
    }
    match std::fs::symlink_metadata(&pd) {
        Ok(m) if m.is_dir() && m.file_attributes() & REPARSE_ATTR == 0 => {}
        _ => return Err(Error(format!("{}: not a plain folder", pd.display()))),
    }
    check_parent(&sd_report(&pd)?).map_err(|e| Error(format!("{}: {}", pd.display(), e.0)))?;
    let sid = elevation::user_sid()?;
    let root = pd.join(ROOT);
    let user = root.join(&sid);
    for (d, sddl, who) in [(&root, root_sddl(), None), (&user, user_sddl(&sid), Some(sid.as_str()))] {
        if std::fs::symlink_metadata(d).is_err() {
            create_secured(d, &sddl)?;
        }
        check_dir(d, who).map_err(|e| Error(format!("{}: {}", d.display(), e.0)))?;
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Group;
    use crate::safety::{Anchors, path_blocks};
    use std::sync::atomic::{AtomicU32, Ordering};

    const USER: &str = "S-1-5-21-1-2-3-1001";
    const BU: &str = "S-1-5-32-545";

    fn good(sid: Option<&str>) -> SdReport {
        SdReport { owner: BA.into(), protected: true, aces: expected_aces(sid) }
    }

    fn ace_of(kind: u8, flags: u8, mask: u32, sid: &str) -> Ace {
        Ace { kind, flags, mask, sid: sid.into() }
    }

    fn msg<T>(r: Result<T>) -> String {
        r.err().map(|e| e.0).unwrap_or_default()
    }

    #[test]
    fn sddl_texts() {
        assert_eq!(root_sddl(), "O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;OW)");
        assert_eq!(user_sddl(USER), format!("{}(A;OICI;0x1200a9;;;{USER})", root_sddl()));
    }

    #[test]
    fn expected_aces_table() {
        let a = expected_aces(None);
        assert_eq!(a.len(), 3);
        assert!(a.windows(2).all(|w| w[0] <= w[1]), "sorted");
        assert!(a.iter().all(|x| x.kind == 0 && x.flags == 3));
        assert!(a.contains(&ace_of(0, 3, 0x1F01FF, "S-1-5-18")) && a.contains(&ace_of(0, 3, 0x1F01FF, "S-1-5-32-544")) && a.contains(&ace_of(0, 3, 0x1200A9, "S-1-3-4")));
        let b = expected_aces(Some(USER));
        assert_eq!(b.len(), 4);
        assert!(b.contains(&ace_of(0, 3, 0x1200A9, USER)));
        assert!(b.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn check_store_dir_table() {
        assert!(check_store_dir(&good(None), None).is_ok());
        assert!(check_store_dir(&good(Some(USER)), Some(USER)).is_ok());
        let mut reordered = good(Some(USER));
        reordered.aces.reverse();
        assert!(check_store_dir(&reordered, Some(USER)).is_ok(), "the order of the ACEs does not matter");
        let with = |f: &dyn Fn(&mut SdReport)| {
            let mut r = good(None);
            f(&mut r);
            msg(check_store_dir(&r, None))
        };
        assert!(with(&|r| r.owner = USER.into()).contains("owned by"));
        assert!(with(&|r| r.protected = false).contains("inherits"));
        assert!(with(&|r| r.aces.push(ace_of(0, 2, 0x116, BU))).contains("unexpected permissions"));
        assert!(with(&|r| r.aces.push(ace_of(0, 0xB, FA, BU))).contains("unexpected permissions"), "an inherit-only ACE is an ACE too");
        assert!(with(&|r| r.aces.push(ace_of(1, 3, FA, BU))).contains("unexpected permissions"), "so is a deny ACE");
        assert!(with(&|r| r.aces.retain(|a| a.sid != OW)).contains("unexpected permissions"), "a missing OWNER RIGHTS ACE");
        assert!(with(&|r| r.aces.iter_mut().filter(|a| a.sid == SY).for_each(|a| a.mask = 0x1200A9)).contains("unexpected permissions"), "a weaker ACE");
        // the user's ACE belongs only where it is expected
        assert!(msg(check_store_dir(&good(Some(USER)), None)).contains("unexpected permissions"));
        assert!(msg(check_store_dir(&good(None), Some(USER))).contains("unexpected permissions"));
    }

    #[test]
    fn check_parent_table() {
        // the measured C:\ProgramData
        let pd = SdReport {
            owner: SY.into(),
            protected: false,
            aces: vec![
                ace_of(0, 0xB, 0x1000_0000, "S-1-3-0"),
                ace_of(0, 3, FA, SY),
                ace_of(0, 3, FA, BA),
                ace_of(0, 3, RX, BU),
                ace_of(0, 2, 0x116, BU),
            ],
        };
        assert!(check_parent(&pd).is_ok());
        let with = |f: &dyn Fn(&mut SdReport)| {
            let mut r = pd.clone();
            f(&mut r);
            msg(check_parent(&r))
        };
        assert!(with(&|r| r.owner = USER.into()).contains("owned by"));
        assert!(with(&|r| r.owner = TI.into()).is_empty(), "TrustedInstaller may own it");
        assert!(with(&|r| r.aces.push(ace_of(0, 2, 0x40, BU))).contains("may delete or re-permission"));
        assert!(with(&|r| r.aces.push(ace_of(0, 3, 0x40000, BU))).contains("may delete or re-permission"));
        assert!(with(&|r| r.aces.push(ace_of(5, 0, 0, ""))).contains("unexpected ACE type 5"));
        assert!(with(&|r| r.aces.push(ace_of(0, 0xB, 0x1000_0000, BU))).is_empty(), "an inherit-only ACE does not apply to the folder itself");
        assert!(with(&|r| r.aces.push(ace_of(1, 3, 0x1000_0000, BU))).is_empty(), "a deny ACE is no way in");
    }

    #[test]
    fn env_mismatch_table() {
        let base = |extra: &[(&'static str, &'static str)]| {
            let mut m: Vec<(&str, &str)> = vec![
                ("SystemRoot", r"C:\WINDOWS"),
                ("windir", r"C:\WINDOWS"),
                ("SystemDrive", "C:"),
                ("ProgramData", r"C:\ProgramData"),
                ("ALLUSERSPROFILE", r"C:\ProgramData"),
                ("PUBLIC", r"C:\Users\Public"),
                ("ProgramFiles", r"C:\Program Files"),
                ("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                ("ProgramW6432", r"C:\Program Files"),
                ("CommonProgramFiles", r"C:\Program Files\Common Files"),
                ("CommonProgramFiles(x86)", r"C:\Program Files (x86)\Common Files"),
                ("CommonProgramW6432", r"C:\Program Files\Common Files"),
            ];
            for (k, v) in extra {
                m.retain(|(x, _)| x != k);
                m.push((k, v));
            }
            m
        };
        let pf_ok: Vec<(&str, Option<String>)> = vec![
            ("ProgramFiles", Some(r"%SystemDrive%\Program Files".into())),
            ("ProgramFiles(x86)", Some(r"%SystemDrive%\Program Files (x86)".into())),
            ("ProgramW6432", Some(r"C:\Program Files".into())),
            ("CommonProgramFiles", Some(r"C:\Program Files\Common Files".into())),
            ("CommonProgramFiles(x86)", Some(r"C:\Program Files (x86)\Common Files".into())),
            ("CommonProgramW6432", Some(r"C:\Program Files\Common Files".into())),
        ];
        let run_pf = |vars: Vec<(&str, &str)>, pf: &[(&str, Option<String>)]| {
            let get = move |name: &str| vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string());
            env_mismatch(&get, r"C:\Windows", r"%SystemDrive%\ProgramData", r"%SystemDrive%\Users\Public", pf)
        };
        let run = |vars: Vec<(&str, &str)>, wd: &str, pd: &str, public: &str| {
            let get = move |name: &str| vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string());
            env_mismatch(&get, wd, pd, public, &pf_ok)
        };
        let (pd, public) = (r"%SystemDrive%\ProgramData", r"%SystemDrive%\Users\Public");
        assert_eq!(run(base(&[]), r"C:\Windows", pd, public), None);
        assert_eq!(run(base(&[("ProgramData", r"C:\ProgramData\")]), r"C:\Windows", pd, public), None, "a trailing backslash");
        let mut no_public = base(&[]);
        no_public.retain(|(k, _)| *k != "PUBLIC");
        assert_eq!(run(no_public, r"C:\Windows", pd, public), None, "an absent variable is skipped");
        let hit = |extra: &[(&'static str, &'static str)], wd: &str, pd: &str, public: &str| run(base(extra), wd, pd, public).unwrap_or_else(|| panic!("expected a mismatch for {extra:?}"));
        assert!(hit(&[("SystemDrive", r"C:\Users\x\d")], r"C:\Windows", pd, public).contains("SystemDrive"), "an overridden SystemDrive");
        assert!(hit(&[("ProgramData", r"D:\PD")], r"C:\Windows", pd, public).contains("ProgramData"));
        assert!(hit(&[("ALLUSERSPROFILE", r"D:\PD")], r"C:\Windows", pd, public).contains("ALLUSERSPROFILE"));
        assert!(hit(&[("PUBLIC", r"D:\Pub")], r"C:\Windows", pd, public).contains("PUBLIC"));
        assert!(hit(&[("SystemRoot", r"D:\Windows")], r"C:\Windows", pd, public).contains("SystemRoot"));
        assert!(hit(&[("windir", r"D:\Windows")], r"C:\Windows", pd, public).contains("windir"));
        assert!(hit(&[], r"C:\Windows", r"%Other%\PD", public).contains("ProgramData"), "an unresolvable raw value");
        assert!(hit(&[], r"\\?\x", pd, public).contains("drive letter"));
        // the Program Files family: each variable against its registry value
        for (var, _) in PF_VARS {
            assert!(hit(&[(var, r"D:\Evil")], r"C:\Windows", pd, public).contains(var), "an overridden {var}");
        }
        assert_eq!(run_pf(base(&[("ProgramFiles", r"c:\program files\")]), &pf_ok), None, "case and a trailing backslash");
        assert_eq!(run(base(&[("CommonProgramFiles(x86)", r"C:\Program Files (x86)\Common Files\")]), r"C:\Windows", pd, public), None, "a trailing backslash");
        let missing: Vec<(&str, Option<String>)> = pf_ok.iter().map(|(v, r)| (*v, if *v == "ProgramFiles" { None } else { r.clone() })).collect();
        assert!(run_pf(base(&[]), &missing).unwrap().contains("ProgramFiles: the registry has no value"), "a set variable with no registry value");
        let mut unset = base(&[]);
        unset.retain(|(k, _)| *k != "ProgramFiles");
        assert_eq!(run_pf(unset, &missing), None, "a missing registry value is a mismatch only when the variable is set");
        let bad_raw: Vec<(&str, Option<String>)> = vec![("ProgramFiles", Some(r"%Other%\PF".into()))];
        assert!(run_pf(base(&[]), &bad_raw).unwrap().contains("ProgramFiles: cannot resolve"), "an unresolvable raw value");
    }

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A fresh folder name inside a temp dir. The secured folders below are left empty, so the temp dir can still delete them.
    fn temp_child() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join(format!("s{}", COUNTER.fetch_add(1, Ordering::SeqCst)));
        (t, p)
    }

    #[test]
    fn secured_dir_readback() {
        let sid = elevation::user_sid().unwrap();
        let (_t, p) = temp_child();
        let elevated = elevation::is_elevated();
        // Without an enabled Administrators group `O:BA` cannot be set (error 1307): the owner stays the user, and the check says so.
        let sddl = if elevated { user_sddl(&sid) } else { user_sddl(&sid).trim_start_matches("O:BA").to_string() };
        create_secured(&p, &sddl).unwrap();
        let r = sd_report(&p).unwrap();
        assert!(r.protected, "no inheritance from the parent");
        let mut have = r.aces.clone();
        have.sort();
        assert_eq!(have, expected_aces(Some(&sid)), "exactly the ACEs of the SDDL, as OI|CI allowed ACEs");
        let c = check_dir(&p, Some(&sid));
        if elevated {
            assert!(c.is_ok(), "{c:?}");
            assert_eq!(r.owner, BA);
        } else {
            assert!(msg(c).contains("owned by"));
        }
        assert!(msg(create_secured(&p, &sddl)).contains("cannot create"), "an existing folder is never reused");
    }

    #[test]
    fn check_dir_refuses() {
        let elevated = elevation::is_elevated();
        let (t, plain) = temp_child();
        std::fs::create_dir(&plain).unwrap();
        let m = msg(check_dir(&plain, None));
        assert!(m.contains(if elevated { "inherits" } else { "owned by" }), "a plain folder: {m}");
        let (target, link) = (t.path().join("target"), t.path().join("link"));
        std::fs::create_dir(&target).unwrap();
        crate::paths::make_junction(&link, &target).unwrap();
        assert!(msg(check_dir(&link, None)).contains("not a plain folder"), "a junction");
        let file = t.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(msg(check_dir(&file, None)).contains("not a plain folder"), "a file");
        assert!(msg(check_dir(&t.path().join("missing"), None)).contains("not a plain folder"), "nothing");
    }

    #[test]
    fn sandbox_store() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(t.path(), "store_unit");
        let root = env.data_dir.parent().unwrap().to_path_buf();
        let want = root.join(SANDBOX_DIR);
        assert_eq!(dir(&env).unwrap(), want);
        let r = reader(&env).unwrap();
        assert_eq!(r.data_dir, want);
        assert!(!r.protected);
        assert!(!want.exists(), "reader creates nothing");
        let o = open(&env).unwrap();
        assert!(o.protected && o.sandbox && want.is_dir() && o.data_dir == want);
        assert!(open(&o).unwrap().protected, "opening an open store is a no-op");
        let blocked = |env: &Env, p: PathBuf| path_blocks(env, &p, Group::ProgramFiles, None, &Anchors::default()).iter().any(|b| b.code == crate::model::BlockCode::ProtectedPath);
        assert!(blocked(&env, want.join("x")), "the sandbox store is a protected tree");
        let real_pd = known_folder(&FOLDERID_ProgramData).unwrap();
        assert!(blocked(&env, real_pd.join(ROOT).join("x")), "so is the real protected store");
    }

    /// `tauri dev` and tests never write under the real ProgramData: the real-system branch refuses before touching anything.
    #[cfg(debug_assertions)]
    #[test]
    fn open_refuses_the_real_system_in_debug() {
        let env = Env::system().unwrap();
        assert_eq!(open(&env).unwrap_err().0, DEBUG_NO_STORE);
    }
}
