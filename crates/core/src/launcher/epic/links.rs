//! Read-only Epic comparisons. Only independent sandbox evidence permits directory probes.
use super::{Record, plausible_location};
use crate::env::Env;
use crate::model::{FileId, InstalledApp};
use crate::{inventory, paths, who};
use serde::Serialize;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE, GetDriveTypeW,
    GetVolumeInformationByHandleW,
};
use windows::core::PCWSTR;

/// Independent fixture data, captured before the manifest is read. Never derive these fields from it.
#[derive(Clone, Copy)]
pub struct Installation<'a> {
    pub identity: (&'a str, &'a str, &'a str),
    pub library: (&'a Path, FileId),
    pub folder: (&'a Path, FileId),
    pub registration: Option<&'a str>,
}

// shortcut: only a complete fixture can attest an Epic-to-desktop mapping, revisit with a verified vendor source.
pub enum Evidence<'a> {
    Unavailable,
    Limited(&'a [InstalledApp]),
    Sandbox {
        env: &'a Env,
        apps: &'a [InstalledApp],
        installations: &'a [Installation<'a>],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    Confirmed,
    ClientOnly,
    Ambiguous,
    Incomplete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Matched,
    NoRegistrationObserved,
    NoIndependentLibrary,
    DesktopUnavailable,
    RegistrationUnverified,
    InstallPending,
    DirectoryUnavailable,
    UnsafeLocation,
    DirectoryChanged,
    ConflictingManifests,
    ConflictingLibraries,
    ConflictingRegistrations,
}

use Reason::*;

impl Reason {
    fn group(self) -> Group {
        match self {
            Matched => Group::Confirmed,
            NoRegistrationObserved | NoIndependentLibrary => Group::ClientOnly,
            ConflictingManifests
            | ConflictingLibraries
            | ConflictingRegistrations
            | UnsafeLocation
            | DirectoryChanged => Group::Ambiguous,
            DesktopUnavailable | RegistrationUnverified | InstallPending | DirectoryUnavailable => {
                Group::Incomplete
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub source: usize,
    pub title: String,
    pub version: String,
    pub incomplete: bool,
    pub group: Group,
    pub reason: Reason,
}

fn plain(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| s.len() <= 1024 && plausible_location(s))
}

// Classify the object-manager name before any drive or filesystem probe.
fn local_device(device: Option<&str>) -> Result<(), Reason> {
    if device
        .ok_or(DirectoryUnavailable)?
        .to_ascii_lowercase()
        .strip_prefix(r"\device\harddiskvolume")
        .is_some_and(|n| {
            n.bytes().all(|c| c.is_ascii_digit())
                && n.parse::<u32>().is_ok()
                && (n.len() == 1 || !n.starts_with('0'))
        })
    {
        Ok(())
    } else {
        Err(UnsafeLocation)
    }
}

fn fixed_ntfs(handle: &File, guid: &Path) -> Result<bool, Reason> {
    const DRIVE_FIXED: u32 = 3;
    let mut name = [0u16; 32];
    let root = crate::wide(guid);
    // SAFETY: the live root handle supplied the NUL-terminated GUID. The output buffer owns all units.
    unsafe {
        GetVolumeInformationByHandleW(
            HANDLE(handle.as_raw_handle()),
            None,
            None,
            None,
            None,
            Some(&mut name),
        )
        .map_err(|_| DirectoryUnavailable)?;
        let ntfs = name
            .iter()
            .copied()
            .take_while(|c| *c != 0)
            .eq("NTFS".encode_utf16());
        Ok(ntfs && GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED)
    }
}

fn open_directory(bound: &Path) -> std::io::Result<File> {
    // Deny writes until the next component has been checked and pinned.
    File::options()
        .access_mode((FILE_READ_ATTRIBUTES | FILE_TRAVERSE).0)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(
            (FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL)
                .0,
        )
        .open(bound)
}

#[derive(Debug)]
pub(super) struct Drive {
    letter: char,
    device: String,
}

impl Drive {
    pub(super) fn check(&self, query: impl FnOnce(char) -> Option<String>) -> Result<(), Reason> {
        if query(self.letter).ok_or(DirectoryUnavailable)? != self.device {
            return Err(DirectoryChanged);
        }
        Ok(())
    }
}

fn pin_with(
    path: &Path,
    mut query: impl FnMut(char) -> Option<String>,
    mut open: impl FnMut(&Path) -> std::io::Result<File>,
) -> Result<(Vec<File>, Drive), Reason> {
    if !plain(path) {
        return Err(UnsafeLocation);
    }
    let text = path.to_str().ok_or(UnsafeLocation)?;
    let letter = text.as_bytes()[0] as char;
    let device = query(letter).ok_or(DirectoryUnavailable)?;
    local_device(Some(&device))?;
    // Never open through a drive letter. It can change between the query and the first open.
    let mut bound = PathBuf::from(format!(r"\\?\GLOBALROOT{device}\"));
    let drive = Drive { letter, device };
    let mut volume = 0;
    let mut pins = Vec::new();
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if let Some(component) = part.file_name() {
            bound.push(component);
        }
        let handle = open(&bound).map_err(|_| DirectoryUnavailable)?;
        let info = paths::info(&handle).map_err(|_| DirectoryUnavailable)?;
        if info.dwFileAttributes & (0x10 | paths::REPARSE_ATTR | 0x1000 | 0x40000 | 0x400000)
            != 0x10
        {
            return Err(UnsafeLocation);
        }
        let actual = paths::final_path(&handle).map_err(|_| DirectoryUnavailable)?;
        if actual.to_str().is_none() || paths::norm(&actual) != paths::norm(part) {
            return Err(UnsafeLocation);
        }
        let guid = paths::final_guid_path(&handle).map_err(|_| DirectoryUnavailable)?;
        if pins.is_empty() {
            if !fixed_ntfs(&handle, &guid)? {
                return Err(UnsafeLocation);
            }
            bound = guid;
            volume = info.dwVolumeSerialNumber;
        } else if guid != bound || info.dwVolumeSerialNumber != volume {
            return Err(DirectoryChanged);
        }
        drive.check(&mut query)?;
        pins.push(handle);
    }
    Ok((pins, drive))
}

/// Hold every verified component while checking descendants. See docs/epic-inventory.md.
pub(super) fn pin_directory(path: &Path) -> Result<(Vec<File>, Drive), Reason> {
    pin_with(path, who::dos_device, open_directory)
}

fn check_directory((path, expected): (&Path, FileId)) -> Result<Vec<File>, Reason> {
    let (pins, _) = pin_directory(path)?;
    let info = paths::info(pins.last().ok_or(UnsafeLocation)?).map_err(|_| DirectoryUnavailable)?;
    if paths::id_of(&info) != expected {
        return Err(DirectoryChanged);
    }
    Ok(pins)
}

fn verify(env: &Env, install: &Installation<'_>) -> Result<(), Reason> {
    let (base, _) = env.sandbox_scope.as_ref().ok_or(UnsafeLocation)?;
    let (root, root_id) = install.library;
    let (folder, folder_id) = install.folder;
    if !env.sandbox
        || !plain(root)
        || !plain(folder)
        || !root.starts_with(base)
        || root == base
        || !folder.starts_with(root)
        || folder == root
    {
        return Err(UnsafeLocation);
    }
    if root_id.volume != folder_id.volume || root_id == folder_id {
        return Err(DirectoryChanged);
    }
    let _root = check_directory(install.library)?;
    check_directory(install.folder)?;
    Ok(())
}

fn overlaps(a: &str, b: &str) -> bool {
    let (parent, child) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    child
        .strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || parent.ends_with('\\') || rest.starts_with('\\'))
}

fn matches_registration(env: &Env, app: &InstalledApp, id: &str, path: &str) -> bool {
    let [source] = app.sources.as_slice() else {
        return false;
    };
    app.id == id
        && inventory::app_id(source, &app.key_name) == id
        && !app.key_name.is_empty()
        && !app.key_name.contains('\\')
        && env
            .uninstall_roots
            .iter()
            .any(|root| source.same(&root.child(&app.key_name)))
        && app.package.is_none()
        && app.manager.is_none()
        && app
            .install_location
            .as_deref()
            .is_some_and(|p| plain(p) && paths::norm(p) == path)
}

type Desktop<'a> = (&'a InstalledApp, Option<String>);

fn assess(record: &Record, path: &str, desktop: &[Desktop<'_>], evidence: &Evidence<'_>) -> Reason {
    if record.incomplete {
        return InstallPending;
    }
    let mut nearby = desktop
        .iter()
        .filter(|(_, location)| location.as_deref().is_some_and(|p| overlaps(p, path)));
    let candidate = nearby.next();
    if nearby.next().is_some() || candidate.is_some_and(|(_, p)| p.as_deref() != Some(path)) {
        return ConflictingRegistrations;
    }
    if candidate.is_some_and(|(app, _)| !app.install_location.as_deref().is_some_and(plain)) {
        return UnsafeLocation;
    }
    let unverified = if candidate.is_some() {
        RegistrationUnverified
    } else {
        NoIndependentLibrary
    };
    let (env, installs) = match evidence {
        Evidence::Unavailable => return DesktopUnavailable,
        Evidence::Limited(_) => return unverified,
        Evidence::Sandbox {
            env, installations, ..
        } => (env, *installations),
    };
    let (namespace, item, app) = &record.identity;
    let identity = (namespace.as_str(), item.as_str(), app.as_str());
    let mut related = installs
        .iter()
        .filter(|i| i.identity == identity || overlaps(&paths::norm(i.folder.0), path));
    let Some(install) = related.next() else {
        return unverified;
    };
    let library_path = paths::norm(install.library.0);
    if related.next().is_some()
        || install.identity != identity
        || paths::norm(install.folder.0) != path
        || installs.iter().any(|other| {
            let same_library = paths::norm(other.library.0) == library_path;
            same_library != (other.library.1 == install.library.1)
                || (other.identity != identity
                    && (other.folder.1 == install.folder.1
                        || other
                            .registration
                            .zip(install.registration)
                            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))))
        })
    {
        return ConflictingLibraries;
    }
    if let Err(reason) = verify(env, install) {
        return reason;
    }
    let Some(id) = install.registration else {
        return if candidate.is_some() {
            RegistrationUnverified
        } else {
            NoRegistrationObserved
        };
    };
    let mut registrations = desktop
        .iter()
        .filter(|(app, _)| app.id.eq_ignore_ascii_case(id));
    let Some((app, _)) = registrations.next() else {
        return if candidate.is_some() {
            ConflictingRegistrations
        } else {
            NoRegistrationObserved
        };
    };
    if registrations.next().is_some() || !matches_registration(env, app, id, path) {
        return ConflictingRegistrations;
    }
    Matched
}

/// Compare one bounded request. Retain every manifest ordinal, including all sides of a conflict.
pub fn compare(records: &[Record], evidence: Evidence<'_>) -> Vec<Row> {
    let Ok(rows) = compare_checked(records, evidence, || Ok::<_, std::convert::Infallible>(()));
    rows
}

pub(super) fn compare_checked<E>(
    records: &[Record],
    evidence: Evidence<'_>,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<Vec<Row>, E> {
    if records.is_empty() {
        return Ok(Vec::new());
    }
    check()?;
    let apps = match &evidence {
        Evidence::Unavailable => &[][..],
        Evidence::Limited(apps) | Evidence::Sandbox { apps, .. } => *apps,
    };
    let mut desktop = Vec::new();
    for app in apps {
        check()?;
        desktop.push((app, app.install_location.as_deref().map(paths::norm)));
    }
    let mut locations = Vec::with_capacity(records.len());
    for record in records {
        check()?;
        locations.push(paths::norm(&record.location));
    }
    let mut rows = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        check()?;
        let conflict = records.iter().enumerate().any(|(j, other)| {
            i != j
                && (record.source == other.source
                    || record.identity == other.identity
                    || overlaps(&locations[i], &locations[j]))
        });
        let reason = if conflict {
            ConflictingManifests
        } else {
            assess(record, &locations[i], &desktop, &evidence)
        };
        rows.push(Row {
            source: record.source,
            title: record.title.clone(),
            version: record.version.clone(),
            incomplete: record.incomplete,
            group: reason.group(),
            reason,
        });
    }
    check()?;
    rows.sort_unstable_by(|a, b| {
        (&a.source, &a.title, &a.version, a.incomplete, a.reason).cmp(&(
            &b.source,
            &b.title,
            &b.version,
            b.incomplete,
            b.reason,
        ))
    });
    Ok(rows)
}

#[test]
fn missing_mapped_and_substituted_drives_fail_before_a_path_probe() {
    assert_eq!(local_device(None), Err(DirectoryUnavailable));
    for mapping in [
        r"\Device\Mup\example.invalid\share",
        r"\Device\LanmanRedirector\Example",
        r"\??\D:\Example",
        r"\Device\HarddiskVolume12\Other",
        r"\Device\HarddiskVolume12.",
        r"\Device\HarddiskVolume01",
        r"\Device\HarddiskVolume4294967296",
    ] {
        assert_eq!(local_device(Some(mapping)), Err(UnsafeLocation));
    }
    assert_eq!(local_device(Some(r"\Device\HarddiskVolume12")), Ok(()));
}

#[test]
fn rejected_or_changed_drive_never_opens_through_a_letter() {
    let path = Path::new(r"Q:\Synthetic\Library");
    for candidate in [None, Some(r"\Device\Mup\Share"), Some(r"\??\C:\Other")] {
        assert!(
            pin_with(
                path,
                |_| candidate.map(str::to_owned),
                |_| panic!("no directory open before local drive proof")
            )
            .is_err()
        );
    }

    let fixture = tempfile::tempdir().unwrap();
    let path = paths::canonical(fixture.path()).unwrap();
    let letter = path.to_str().unwrap().as_bytes()[0] as char;
    let device = who::dos_device(letter).unwrap();
    let mut opens = 0;
    let mut queries = 0;
    let result = pin_with(
        &path,
        |_| {
            queries += 1;
            if queries <= 2 {
                Some(device.clone())
            } else {
                Some(r"\Device\Mup\Share".to_owned())
            }
        },
        |bound| {
            opens += 1;
            match opens {
                1 => assert_eq!(bound, PathBuf::from(format!(r"\\?\GLOBALROOT{device}\"))),
                2 => assert!(bound.to_str().unwrap().starts_with(r"\\?\Volume{")),
                _ => panic!("a changed drive must stop the walk"),
            }
            open_directory(bound)
        },
    );
    assert_eq!(result.unwrap_err(), DirectoryChanged);
    assert_eq!((opens, queries), (2, 3));
}

#[test]
fn comparison_skips_empty_input_and_interrupts_before_finishing() {
    let app: InstalledApp = serde_json::from_value(serde_json::json!({
        "id":"a", "keyName":"A", "displayName":"A", "sources":[],
        "perUser":true, "windowsInstaller":false, "installLocation":r"Q:\Synthetic\Game1"
    }))
    .unwrap();
    let apps = [app];
    let none = Evidence::Limited(&apps);
    let empty = compare_checked(&[], none, || -> Result<(), ()> {
        panic!("no desktop work for an empty request")
    });
    assert_eq!(empty, Ok(Vec::new()));
    let record = |source| Record {
        source,
        title: "Test".into(),
        version: "1".into(),
        incomplete: false,
        identity: ("test".into(), "fixture".into(), source.to_string()),
        location: PathBuf::from(format!(r"Q:\Synthetic\Game{source}")),
    };
    let records = [record(1), record(2)];
    let expired = compare_checked(&records, Evidence::Limited(&apps), || Err("too late"));
    assert_eq!(expired, Err("too late"));
    let mut checks = 0;
    let result = compare_checked(&records, Evidence::Unavailable, || {
        checks += 1;
        if checks == 5 { Err("expired") } else { Ok(()) }
    });
    assert_eq!(result, Err("expired"));
    assert_eq!(checks, 5);
}
