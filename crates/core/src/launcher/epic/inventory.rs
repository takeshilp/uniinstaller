//! Manual, read-only inventory of Epic manifests. See docs/epic-inventory.md.
use super::{Budget, MAX_ENTRIES, MAX_FILE, MAX_TOTAL, Reason, links};
use crate::env::{Env, SANDBOX_MARKER};
use crate::model::InstalledApp;
use crate::{paths, read_checkpoint, who};
use serde::Serialize;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
    FileIdBothDirectoryInfo, FileIdType, GetFileInformationByHandleEx, OpenFileById,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_ProgramData, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath};

const PARTS: [&str; 4] = ["Epic", "EpicGamesLauncher", "Data", "Manifests"];
const UNSAFE: u32 = paths::REPARSE_ATTR | 0x1000 | 0x40000 | 0x400000;
const DIRECTORY: u32 = 0x10;
const FLAGS: u32 = FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_OPEN_NO_RECALL.0;
// shortcut: cooperative deadline between local Windows calls, revisit if a single call can stall the report.
const TIME_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Absent,
    Empty,
    Partial,
    Error,
    Complete,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    UnsafeSource,
    Unreadable,
    UnsafeEntry,
    Changed,
    Unsupported,
    Corrupt,
    EntryLimit,
    FileLimit,
    TotalLimit,
    TimeLimit,
    DesktopUnavailable,
}

use Problem::*;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub source: Option<usize>,
    pub reason: Problem,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub status: Status,
    pub rows: Vec<links::Row>,
    pub issues: Vec<Issue>,
}

struct Source {
    directory: PathBuf,
    handle: File,
    volume: u32,
    drive: links::Drive,
}

impl Source {
    fn checked_write_time(&self) -> Result<u64, Problem> {
        self.drive
            .check(who::dos_device)
            .map_err(|_| UnsafeSource)?;
        let info = paths::info(&self.handle).map_err(|_| Unreadable)?;
        if info.dwFileAttributes & (UNSAFE | DIRECTORY) != DIRECTORY
            || info.dwVolumeSerialNumber != self.volume
            || paths::final_guid_path(&self.handle).map_err(|_| Changed)? != self.directory
        {
            return Err(Changed);
        }
        let write = info.ftLastWriteTime;
        Ok(u64::from(write.dwHighDateTime) << 32 | u64::from(write.dwLowDateTime))
    }
}

fn system_root() -> Result<PathBuf, Problem> {
    // SAFETY: copy the shell's allocated string and release it even when UTF-16 decoding fails.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DONT_VERIFY, None)
            .map_err(|_| UnsafeSource)?;
        let text = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        text.map(PathBuf::from).map_err(|_| UnsafeSource)
    }
}

fn root(env: &Env) -> Result<&Path, Problem> {
    let path = env.folders.raw.get("ProgramData").ok_or(UnsafeSource)?;
    if env.folders.named.get("ProgramData") != Some(path)
        || path.components().count() + PARTS.len() > 32
    {
        return Err(UnsafeSource);
    }
    match (env.sandbox, &env.sandbox_scope) {
        (true, Some((base, _))) if base.join("pd") == *path => {}
        (false, None) if system_root()? == *path => {}
        _ => return Err(UnsafeSource),
    }
    Ok(path)
}

fn plain_file(attrs: u32) -> bool {
    attrs & (UNSAFE | DIRECTORY) == 0
}

fn checkpoint(stop: &AtomicBool, deadline: Instant) -> Result<(), Problem> {
    if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
        Err(TimeLimit)
    } else {
        Ok(())
    }
}

fn opened_directory(
    result: io::Result<File>,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<Option<File>, Problem> {
    // A late NotFound cannot establish that the source was absent within the budget.
    checkpoint(stop, deadline)?;
    match result {
        Ok(dir) => Ok(Some(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Unreadable),
    }
}

fn source(env: &Env, stop: &AtomicBool, deadline: Instant) -> Result<Option<Source>, Problem> {
    let base = root(env)?;
    checkpoint(stop, deadline)?;
    let anchor = if env.sandbox {
        base.parent().ok_or(UnsafeSource)?
    } else {
        base
    };
    let (mut pins, drive) = links::pin_directory(anchor).map_err(|e| match e {
        links::Reason::DirectoryUnavailable => Unreadable,
        _ => UnsafeSource,
    })?;
    checkpoint(stop, deadline)?;
    let pin = pins.last().ok_or(UnsafeSource)?;
    let volume = paths::id_of(&paths::info(pin).map_err(|_| Unreadable)?).volume;
    // Continue through the opened local volume, independent of later drive-letter changes.
    let mut directory = paths::final_guid_path(pin).map_err(|_| UnsafeSource)?;
    if env.sandbox {
        let marker = directory.join(SANDBOX_MARKER);
        let file = File::options()
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FLAGS)
            .open(marker)
            .map_err(|_| UnsafeSource)?;
        let info = paths::info(&file).map_err(|_| UnsafeSource)?;
        if !plain_file(info.dwFileAttributes) || info.nNumberOfLinks != 1 {
            return Err(UnsafeSource);
        }
        pins.push(file);
    }
    for part in env.sandbox.then_some("pd").into_iter().chain(PARTS) {
        checkpoint(stop, deadline)?;
        directory.push(part);
        let last = part == "Manifests";
        let access = if last {
            FILE_LIST_DIRECTORY
        } else {
            FILE_TRAVERSE
        };
        let opened = File::options()
            .access_mode((FILE_READ_ATTRIBUTES | access).0)
            .share_mode(if last {
                (FILE_SHARE_READ | FILE_SHARE_WRITE).0
            } else {
                FILE_SHARE_READ.0
            })
            .custom_flags(FLAGS | FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&directory);
        drive.check(who::dos_device).map_err(|_| UnsafeSource)?;
        let Some(dir) = opened_directory(opened, stop, deadline)? else {
            return Ok(None);
        };
        let info = paths::info(&dir).map_err(|_| Unreadable)?;
        if info.dwFileAttributes & (UNSAFE | DIRECTORY) != DIRECTORY
            || info.dwVolumeSerialNumber != volume
            || paths::final_guid_path(&dir).map_err(|_| UnsafeSource)? != directory
        {
            return Err(UnsafeSource);
        }
        if last {
            // Let go of shared ancestors before enumerating. This handle cannot be renamed.
            return Ok(Some(Source {
                directory,
                handle: dir,
                volume,
                drive,
            }));
        }
        pins.push(dir);
    }
    Err(UnsafeSource)
}

struct Entry {
    path: PathBuf,
    index: i64,
    len: usize,
    written: u64,
}

fn inspect(item: &FILE_ID_BOTH_DIR_INFO, name: &str, directory: &Path) -> Result<Entry, Problem> {
    let stem = name.rsplit_once('.').ok_or(UnsafeEntry)?.0;
    if stem.len() > 64
        || !stem
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        || !super::super::valid_install_dir(stem)
        || name.ends_with([' ', '.'])
        || !plain_file(item.FileAttributes)
        || item.FileId == 0
    {
        return Err(UnsafeEntry);
    }
    let len = usize::try_from(item.EndOfFile).map_err(|_| FileLimit)?;
    if len > MAX_FILE {
        return Err(FileLimit);
    }
    Ok(Entry {
        path: directory.join(name),
        index: item.FileId,
        len,
        written: item.LastWriteTime as u64,
    })
}

fn directory_record(bytes: &[u8]) -> Result<(FILE_ID_BOTH_DIR_INFO, Vec<u16>), Problem> {
    if bytes.len() < size_of::<FILE_ID_BOTH_DIR_INFO>() {
        return Err(Unreadable);
    }
    // SAFETY: this checked prefix consists entirely of integers. The variable name is bounded below.
    let item = unsafe {
        bytes
            .as_ptr()
            .cast::<FILE_ID_BOTH_DIR_INFO>()
            .read_unaligned()
    };
    let next = item.NextEntryOffset as usize;
    let len = item.FileNameLength as usize;
    let start = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    if !(2..=510).contains(&len)
        || !len.is_multiple_of(2)
        || next != 0 && (!next.is_multiple_of(8) || next < start + len || next > bytes.len())
    {
        return Err(Unreadable);
    }
    let name = bytes
        .get(start..start + len)
        .ok_or(Unreadable)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Ok((item, name))
}

fn list(
    source: &Source,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<Result<Entry, Problem>>, Problem> {
    let mut entries = Vec::new();
    let mut count = 0;
    #[repr(align(8))]
    struct Page([u8; 8192]);
    loop {
        checkpoint(stop, deadline)?;
        source
            .drive
            .check(who::dos_device)
            .map_err(|_| UnsafeSource)?;
        let mut page = Page([0; 8192]);
        // SAFETY: the live directory handle has list access and the aligned page owns all advertised bytes.
        let result = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(source.handle.as_raw_handle()),
                FileIdBothDirectoryInfo,
                page.0.as_mut_ptr().cast(),
                page.0.len() as u32,
            )
        };
        checkpoint(stop, deadline)?;
        if let Err(e) = result {
            if e.code() == windows::core::HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                break;
            }
            return Err(Unreadable);
        }
        let mut bytes = &page.0[..];
        loop {
            let (item, raw) = directory_record(bytes)?;
            if raw != [46] && raw != [46, 46] {
                count += 1;
                if count > MAX_ENTRIES {
                    return Err(EntryLimit);
                }
                match String::from_utf16(&raw) {
                    Err(_) => entries.push((raw, Err(UnsafeEntry))),
                    Ok(name)
                        if name
                            .trim_end_matches([' ', '.'])
                            .to_ascii_lowercase()
                            .ends_with(".item") =>
                    {
                        entries.push((raw, inspect(&item, &name, &source.directory)));
                    }
                    Ok(_) => {}
                }
            }
            if item.NextEntryOffset == 0 {
                break;
            }
            bytes = &bytes[item.NextEntryOffset as usize..];
        }
    }
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(entries.into_iter().map(|(_, item)| item).collect())
}

fn payload(
    entry: &Entry,
    source: &Source,
    remaining: &mut usize,
    stop: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<u8>, Problem> {
    if entry.len > *remaining {
        return Err(TotalLimit);
    }
    source
        .drive
        .check(who::dos_device)
        .map_err(|_| UnsafeSource)?;
    let descriptor = FILE_ID_DESCRIPTOR {
        dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
        Type: FileIdType,
        Anonymous: FILE_ID_DESCRIPTOR_0 {
            FileId: entry.index,
        },
    };
    // SAFETY: the open directory selects the local volume. A successful handle has one File owner.
    let mut file = unsafe {
        let handle = OpenFileById(
            HANDLE(source.handle.as_raw_handle()),
            &descriptor,
            GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
        )
        .map_err(|_| Unreadable)?;
        File::from_raw_handle(handle.0)
    };
    let info = paths::info(&file).map_err(|_| Unreadable)?;
    if !plain_file(info.dwFileAttributes) || info.nNumberOfLinks != 1 {
        return Err(UnsafeEntry);
    }
    let write = info.ftLastWriteTime;
    if paths::id_of(&info).index != entry.index as u64
        || info.dwVolumeSerialNumber != source.volume
        || entry.written != (u64::from(write.dwHighDateTime) << 32 | u64::from(write.dwLowDateTime))
        || info.nFileSizeHigh != 0
        || info.nFileSizeLow as usize != entry.len
        || paths::final_guid_path(&file).map_err(|_| Changed)? != entry.path
    {
        return Err(Changed);
    }
    source.checked_write_time()?;
    checkpoint(stop, deadline)?;
    // A failed read can already have consumed bytes. Charge the full amount first.
    *remaining -= entry.len;
    let mut bytes = vec![0; entry.len];
    file.read_exact(&mut bytes).map_err(|_| Unreadable)?;
    Ok(bytes)
}

fn scan(
    env: &Env,
    apps: Option<&[InstalledApp]>,
    stop: &AtomicBool,
    deadline: Instant,
    mut before_open: impl FnMut(usize),
) -> Result<Report, Problem> {
    let mut report = Report {
        status: Status::Absent,
        rows: Vec::new(),
        issues: Vec::new(),
    };
    checkpoint(stop, deadline)?;
    let found = source(env, stop, deadline)?;
    checkpoint(stop, deadline)?;
    let Some(source) = found else {
        return Ok(report);
    };
    let initial = source.checked_write_time()?;
    let entries = list(&source, stop, deadline)?;
    let mut budget = Budget::default();
    let mut remaining = MAX_TOTAL;
    let mut records = Vec::new();
    for (n, entry) in entries.into_iter().enumerate() {
        let ordinal = n + 1;
        before_open(ordinal);
        checkpoint(stop, deadline)?;
        let result = entry
            .and_then(|entry| payload(&entry, &source, &mut remaining, stop, deadline))
            .and_then(|bytes| {
                checkpoint(stop, deadline)?;
                budget
                    .parse(ordinal, &bytes)
                    .map_err(|error| match error.reason {
                        Reason::Limit => FileLimit,
                        Reason::Corrupt => Corrupt,
                        Reason::Unsupported => Unsupported,
                    })
            });
        match result {
            Ok(record) => records.push(record),
            Err(TimeLimit) => return Err(TimeLimit),
            Err(UnsafeSource) => return Err(UnsafeSource),
            Err(reason) => {
                report.issues.push(Issue {
                    source: Some(ordinal),
                    reason,
                });
                if reason == TotalLimit {
                    break;
                }
            }
        }
    }
    checkpoint(stop, deadline)?;
    if source.checked_write_time()? != initial {
        report.issues.push(Issue {
            source: None,
            reason: Changed,
        });
    }
    drop(source);
    checkpoint(stop, deadline)?;
    if apps.is_none() && !records.is_empty() {
        report.issues.push(Issue {
            source: None,
            reason: DesktopUnavailable,
        });
    }
    let evidence = apps.map_or(links::Evidence::Unavailable, links::Evidence::Limited);
    report.rows = links::compare_checked(&records, evidence, || checkpoint(stop, deadline))?;
    if Instant::now() >= deadline {
        report.issues.push(Issue {
            source: None,
            reason: TimeLimit,
        });
    }
    report.status = if !report.issues.is_empty() {
        Status::Partial
    } else if report.rows.is_empty() {
        Status::Empty
    } else {
        Status::Complete
    };
    Ok(report)
}

fn read_with(
    env: &Env,
    apps: Option<&[InstalledApp]>,
    stop: &AtomicBool,
    deadline: Instant,
    before_open: impl FnMut(usize),
) -> crate::Result<Report> {
    read_checkpoint(stop)?;
    let result = scan(env, apps, stop, deadline, before_open);
    read_checkpoint(stop)?;
    Ok(result.unwrap_or_else(|reason| Report {
        status: match reason {
            EntryLimit | TimeLimit | UnsafeEntry => Status::Partial,
            _ => Status::Error,
        },
        rows: Vec::new(),
        issues: vec![Issue {
            source: None,
            reason,
        }],
    }))
}

/// One explicit request. Only an in-process desktop snapshot is accepted. No app or path comes from the page.
pub fn read(env: &Env, apps: Option<&[InstalledApp]>, stop: &AtomicBool) -> crate::Result<Report> {
    read_with(env, apps, stop, Instant::now() + TIME_LIMIT, |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> (tempfile::TempDir, Env, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let env = Env::sandbox(temp.path(), "epic_manual");
        fs::write(temp.path().join(SANDBOX_MARKER), b"synthetic").unwrap();
        let dir = env.folders.raw["ProgramData"].join(PARTS.join("\\"));
        fs::create_dir_all(&dir).unwrap();
        for name in ["a.item", "b.item"] {
            fs::write(dir.join(name), b"{}").unwrap();
        }
        (temp, env, dir)
    }

    #[test]
    fn reparse_and_recall_file_attributes_are_rejected_individually() {
        for flag in [paths::REPARSE_ATTR, 0x10, 0x1000, 0x40000, 0x400000] {
            assert!(!plain_file(0x20 | flag));
        }
        assert!(plain_file(0x20));
    }

    #[test]
    fn native_pages_reject_short_headers_overlapping_offsets_and_bad_name_lengths() {
        let mut bytes = [0u8; 256];
        let size = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength);
        let start = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
        assert_eq!(directory_record(&bytes[..1]).unwrap_err(), Unreadable);
        for len in [0u32, 1, 3, 200, 512] {
            bytes[size..size + 4].copy_from_slice(&len.to_le_bytes());
            assert_eq!(directory_record(&bytes).unwrap_err(), Unreadable);
        }
        bytes[size..size + 4].copy_from_slice(&2u32.to_le_bytes());
        bytes[start] = b'a';
        for offset in [1u32, 8, 105, 512] {
            bytes[..4].copy_from_slice(&offset.to_le_bytes());
            assert_eq!(directory_record(&bytes).unwrap_err(), Unreadable);
        }
        bytes[..4].copy_from_slice(&128u32.to_le_bytes());
        assert_eq!(directory_record(&bytes).unwrap().1, [97]);
    }

    #[test]
    fn a_listed_file_moved_outside_the_root_cannot_consume_a_single_byte() {
        let (temp, env, dir) = fixture();
        let stop = AtomicBool::new(false);
        let deadline = Instant::now() + TIME_LIMIT;
        let src = source(&env, &stop, deadline).unwrap().unwrap();
        let original = list(&src, &stop, deadline).unwrap().remove(0).unwrap();
        fs::rename(dir.join("a.item"), temp.path().join("moved.item")).unwrap();
        let mut remaining = MAX_TOTAL;
        assert_eq!(
            payload(&original, &src, &mut remaining, &stop, deadline),
            Err(Changed)
        );
        assert_eq!(remaining, MAX_TOTAL);
    }

    #[test]
    fn held_parents_resist_exchange_before_the_first_byte() {
        let (_temp, env, dir) = fixture();
        let mut attempted = false;
        let result = read_with(
            &env,
            Some(&[]),
            &AtomicBool::new(false),
            Instant::now() + TIME_LIMIT,
            |ordinal| {
                if ordinal == 1 {
                    attempted = true;
                    for folder in [&dir, dir.parent().unwrap()] {
                        let err = fs::rename(folder, folder.with_file_name("swapped")).unwrap_err();
                        assert!(matches!(err.raw_os_error(), Some(5 | 32)));
                    }
                }
            },
        )
        .unwrap();
        assert!(attempted);
        assert!(result.issues.iter().all(|i| i.reason == Corrupt));
        assert_eq!(result.issues.len(), 2);
        fs::rename(&dir, dir.with_file_name("after")).unwrap();
    }

    #[test]
    fn same_length_replacement_between_listing_and_open_is_rejected() {
        let (_temp, env, dir) = fixture();
        let result = read_with(
            &env,
            Some(&[]),
            &AtomicBool::new(false),
            Instant::now() + TIME_LIMIT,
            |ordinal| {
                if ordinal == 1 {
                    let path = dir.join("a.item");
                    fs::rename(&path, dir.join("previous")).unwrap();
                    fs::write(&path, b"[]").unwrap();
                }
            },
        )
        .unwrap();
        assert_eq!(result.status, Status::Partial);
        assert_eq!(
            result.issues[0],
            Issue {
                source: Some(1),
                reason: Changed
            }
        );
        assert_eq!(
            result.issues[1],
            Issue {
                source: Some(2),
                reason: Corrupt
            }
        );
    }

    #[test]
    fn cancellation_after_one_file_discards_the_whole_answer_and_releases_pins() {
        let (_temp, env, dir) = fixture();
        let stop = AtomicBool::new(false);
        let mut seen = Vec::new();
        let result = read_with(
            &env,
            Some(&[]),
            &stop,
            Instant::now() + TIME_LIMIT,
            |ordinal| {
                seen.push(ordinal);
                if ordinal == 2 {
                    stop.store(true, Ordering::Release);
                }
            },
        );
        assert_eq!(seen, [1, 2]);
        assert_eq!(result.unwrap_err().0, "READ_CANCELLED");
        fs::rename(&dir, dir.with_file_name("after")).unwrap();
    }

    #[test]
    fn late_missing_directory_is_a_timeout_before_any_comparison() {
        let stop = AtomicBool::new(false);
        let missing = || Err(io::Error::from(io::ErrorKind::NotFound));
        let expired = Instant::now();
        assert_eq!(
            opened_directory(missing(), &stop, expired).unwrap_err(),
            TimeLimit
        );
        assert!(
            opened_directory(missing(), &stop, Instant::now() + TIME_LIMIT)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn expired_budget_is_not_an_empty_report() {
        let (_temp, env, _dir) = fixture();
        let report = read_with(
            &env,
            Some(&[]),
            &AtomicBool::new(false),
            Instant::now(),
            |_| panic!("expired before processing"),
        )
        .unwrap();
        assert_eq!(report.status, Status::Partial);
        assert_eq!(
            report.issues,
            [Issue {
                source: None,
                reason: TimeLimit
            }]
        );
        assert!(report.rows.is_empty());
    }
}
