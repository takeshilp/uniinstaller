# Deletion without a copy

Legacy behavior for the public 0.15.0 packages and operations created before the 0.19 policy.
New operations in the [0.19 development build](volume-quarantine.md) keep a verified copy on a separate
fixed NTFS drive or stop. Rescanning an older operation keeps its D2 rules. See [safety](safety.md).

## Deletion without a copy (D2, roadmap simplify-review)
D2 uses only the primary store's quarantine. A path on **another local NTFS volume** (file system name `NTFS`, drive
type fixed or removable, `paths::local_ntfs`) is therefore deleted for good, with no backup, after one confirmation:
- Scan (`scan::eval_path`): such a path gets no `OtherVolume` block. `Candidate.no_copy` is set in `scan::make` when the identity's volume differs from the data folder's
  and no `OtherVolume` or `Unverifiable` block stands. Any other other-volume path (a network drive, exFAT, ReFS, a UNC path, an unreadable volume) keeps
  `OtherVolume` with the detail `NOT_LOCAL_NTFS`. An unreadable data volume keeps `Unverifiable` and is refused at apply (`DATA_VOLUME_UNKNOWN`).
- Apply (`ops::no_copy_branch`, a pure function of the live volume, the data volume, the plan row's `no_copy` and `local_ntfs`): quarantine when the volumes are equal;
  no copy only when they differ, the object is local NTFS and the plan row said `no_copy`; otherwise `Changed` with `NO_COPY_UNSEEN` (the volume changed since the
  scan: look again) or `Blocked` (`NOT_LOCAL_NTFS`, `DATA_VOLUME_UNKNOWN`).
- The delete (`paths::delete_checked`): the object is opened as itself and its identity compared with the plan's; another object is left alone (`Changed`). A file or a
  link is deleted through that handle (a link as the link, never its target; read-only included). A folder is held without delete sharing, renamed through the handle to
  its tomb `~uni<item index>` in the same parent, emptied child by child (`remove_dir_all` does not follow links) and deleted through the same handle: a folder with
  an open file inside fails the rename (error 5) with nothing deleted (`Locked`/`AccessDenied`), and nothing is ever deleted by path after the check.
- The record (`ItemRecord.no_copy = { id, tomb }`) is saved before the delete starts, with no quarantine path. Success: `Removed` with the detail `DELETED_NO_COPY`.
  A delete that fails part-way renames the folder back under its own name: `Failed` with `PARTLY_DELETED` (scan again; never retried). If the rename back fails too, the
  item stays `InProgress` and the next apply of the operation (retry, "Повторить", `uni apply --retry`) finishes it (`ops::finish_tombs`: only a stored name of the
  shape `~uni<1 to 6 digits>`, only in the parent of the item's own path, only a plain folder whose identity equals the record's; anything else is `Changed`). A scan, a
  purge and the package flow only look at a tomb (`recover_in_progress` closes a record only when the original and the tomb are both certainly absent).
- Restore: these items have no backup. `uni history` and `uni restore` say "N item(s) were deleted without a backup and cannot be restored"; an operation of only such
  items offers no restore (`uni restore` exits 2); when everything else was restored the operation ends `PartiallyRestored` with `NO_COPY_LEFT`. `retention_from` never
  ages out an operation that holds no backup.
- A protected operation's quarantine volume is the ProgramData volume, so leftovers in a profile on another NTFS drive become no-copy rows for it; a portable copy of the
  program (docs/portable.md) on another drive does the same for every file leftover on C:.
- Shortcuts (`// shortcut:` in `paths.rs`, `scan.rs`): an interrupted folder delete is finished only by the next apply of that operation; a delete that fails part-way
  leaves the folder partly deleted; no-copy needs a local NTFS volume (upgrade: measure ReFS, exFAT, SMB); there is no per-volume quarantine (upgrade: one quarantine folder
  per volume if users want undo across drives).
