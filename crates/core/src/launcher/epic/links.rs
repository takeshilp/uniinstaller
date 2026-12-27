//! Read-only Epic comparisons. Only independent sandbox evidence permits directory probes.
use super::{Record, plausible_location};
use crate::env::Env;
use crate::model::{FileId, InstalledApp};
use crate::{inventory, orphans::disk, paths, who};
use serde::Serialize;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE,
};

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
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    {
        Ok(())
    } else {
        Err(UnsafeLocation)
    }
}

/// Hold every component while checking descendants. Refuse aliases before looking below them.
pub(super) fn pin_directory(path: &Path) -> Result<Vec<File>, Reason> {
    if !plain(path) {
        return Err(UnsafeLocation);
    }
    let text = path.to_str().ok_or(UnsafeLocation)?;
    local_device(who::dos_device(text.as_bytes()[0] as char).as_deref())?;
    if !disk::fixed_drive(text) {
        return Err(UnsafeLocation);
    }
    let mut pins = Vec::new();
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        // Unlike a journal pin, also deny writes to prevent a parent acquiring a reparse point.
        let handle = File::options()
            .access_mode((FILE_READ_ATTRIBUTES | FILE_TRAVERSE).0)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(
                (FILE_FLAG_OPEN_REPARSE_POINT
                    | FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_NO_RECALL)
                    .0,
            )
            .open(part)
            .map_err(|_| DirectoryUnavailable)?;
        let attrs = paths::info(&handle)
            .map_err(|_| DirectoryUnavailable)?
            .dwFileAttributes;
        if attrs & (0x10 | paths::REPARSE_ATTR | 0x1000 | 0x40000 | 0x400000) != 0x10 {
            return Err(UnsafeLocation);
        }
        let actual = paths::final_path(&handle).map_err(|_| DirectoryUnavailable)?;
        if actual.to_str().is_none() || paths::norm(&actual) != paths::norm(part) {
            return Err(UnsafeLocation);
        }
        if pins.is_empty() && !paths::local_ntfs(&handle).map_err(|_| DirectoryUnavailable)? {
            return Err(UnsafeLocation);
        }
        pins.push(handle);
    }
    Ok(pins)
}

fn check_directory((path, expected): (&Path, FileId)) -> Result<Vec<File>, Reason> {
    let pins = pin_directory(path)?;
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
    let apps = match &evidence {
        Evidence::Unavailable => &[][..],
        Evidence::Limited(apps) | Evidence::Sandbox { apps, .. } => *apps,
    };
    let desktop: Vec<_> = apps
        .iter()
        .map(|app| (app, app.install_location.as_deref().map(paths::norm)))
        .collect();
    let locations: Vec<_> = records.iter().map(|r| paths::norm(&r.location)).collect();
    let mut rows = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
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
    rows.sort_unstable_by(|a, b| {
        (&a.source, &a.title, &a.version, a.incomplete, a.reason).cmp(&(
            &b.source,
            &b.title,
            &b.version,
            b.incomplete,
            b.reason,
        ))
    });
    rows
}

#[test]
fn missing_mapped_and_substituted_drives_fail_before_a_path_probe() {
    assert_eq!(local_device(None), Err(DirectoryUnavailable));
    for mapping in [
        r"\Device\Mup\example.invalid\share",
        r"\Device\LanmanRedirector\Example",
        r"\??\D:\Example",
        r"\Device\HarddiskVolume12\Other",
    ] {
        assert_eq!(local_device(Some(mapping)), Err(UnsafeLocation));
    }
    assert_eq!(local_device(Some(r"\Device\HarddiskVolume12")), Ok(()));
}
