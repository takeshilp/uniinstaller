# Quarantine on a second volume

Local 0.19 development milestone, 2026-12-20. Covers [E-1 to E-4](plan-after-0.15.md#e-quarantine-on-a-second-volume).
The public 0.15.0 packages still use [D2](no-copy.md).

## Owner decision

- New cleanup operations may move a leftover on another drive into quarantine **on that same drive**
  only for a local fixed NTFS volume. If the required volume or its safe storage is unavailable, stop.
  A failed check or move never authorizes permanent deletion.
- Uninstalling Uniinstaller leaves the quarantine and machine-local operation journals in place.
  [Guest tests](lab-volumes.md) cover silent uninstall and the optional app data removal checkbox.
  Keep both for recovery. This does not disable [retention](backups.md) or an explicit purge.
- An existing operation keeps the policy it started with, including on rescan. Older D2 decisions still
  require the original separate confirmation. A completed D2 deletion has no backup.
- These guarantees cover reviewed leftovers. The program's own uninstaller runs separately and can
  make irreversible changes. Same-store-volume quarantine, registry backups, package data and
  [other users' profiles](profiles.md) retain their existing rules.

## What the user sees

Review counts a verified secondary choice once under quarantine. Its row and the summary explain where
the files stay and how to get them back. Quarantined files still occupy space. Unsupported or unsafe
rows are disabled, even with a manual unblock. An unavailable source is a reason to check again.
The [CLI](cli.md) shows the destination policy and count before applying the selection.

In History, check the selected backup before restoring. Reconnect the original disk at the original
letter, then check again. A different disk at that letter, a replaced folder and a busy file require
different fixes. A mixed selection stops if one required disk is unavailable. The user can explicitly
select a different available item, such as a registry key. A blocked restore never initiates a purge.

## Identity and storage

`crates/core/src/volume.rs` is the only builder of secondary destinations. The caller supplies the
operation ID and selected item IDs or stamps. No helper request accepts a vault, mount or slot path.

1. Open a local drive root and obtain its [GUID name](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-volume)
   through [the handle](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew).
   Require Windows `DRIVE_FIXED` and `NTFS`. Compare the live GUID and the 64-bit volume serial from
   [FILE_ID_INFO](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info).
   Resolve the target from this live mount. A recorded GUID is evidence only.
2. Check the original parent and object's file IDs, final names, kinds and volume. Refuse aliases, streams,
   relative components, reparse objects and files with multiple hard links. A drive letter alone is insufficient.
   Detection uses the drive type Windows reports. It does not infer a device's bus or physical enclosure.
3. At the volume root, validate the owner and permissions against the protected store's parent rule.
   Refuse an untrusted party's ability to replace children or change security. A missing vault during
   a scan requires permission to create a subdirectory. A probe creates nothing.
4. Use `Uniinstaller-Quarantine-U-<SID>` for a user store and `Uniinstaller-Quarantine-P-<SID>`
   for a protected store. Require a plain directory, its exact final path, owner and protected DACL.
   The user directory grants full control only to that user, Administrators and SYSTEM. The protected
   one uses the [administrator-owned descriptor](elevation.md) with user read access.
   The seeded debug sandbox confines both names to the seed and never needs elevation.
5. The operation directory and journal stay in the original machine-local store, including in
   [portable mode](portable.md). A slot name includes the validated operation ID, primary data directory
   ID, source file index and a fresh 16-byte random token. Compare the live store, store kind, vault and
   object IDs on every use. Reserve vault names from scanning and forced removal.

## Journal and failures

| Durable point | Action and restart rule |
| --- | --- |
| Reviewed plan | Verify chosen sources before applying anything. Repeat the check at each move. Keep all existing protection, identity, rights and consent checks. |
| Apply intent | Create or reopen the checked vault. Save and flush `InProgress` with its slot before the rename. A failed journal write leaves the original in place. |
| Apply result | Rename by handle into the pinned vault without replacement. Save the outcome immediately. Do not prune the original parent. |
| Interrupted move | A verified object in its slot proves the move. The same object still at the original name allows a retry. Ambiguous evidence preserves the pending record. |
| Restore intent | Check the selected volumes before marking the chosen items. Save `restoreMs` before any restore. Check live permissions, identities, name and parent again at execution. |
| Restore result | Move the verified payload by handle into the original parent and save the outcome. The same original object with no slot can close an interrupted restore. Never overwrite, merge or synthesize an empty tree. |
| Purge decision | Open and check **all** listed secondary slots before marking `backupDeleted`. Failure leaves the other backups available. Retention uses this same path. |
| Per-item purge | Save `purging` for that slot before deleting its verified object. Keep all intents until final cleanup. Retry tolerates a removed slot with recorded intent only after revalidating its storage. A restored or never-moved original is left alone. |

An interruption can leave completed items alongside pending ones. There is no cross-volume transaction.
Once a purge is committed, only finishing that purge is available. The final save strips the backup fields.
An empty secured vault can remain and be reused. It may belong to other operations, so no sweep removes
a directory just because it has the expected name.

## Format and checks

See [schema 5](data-model.md#secondary-volume-quarantine) and the [two-volume lab](lab-volumes.md).
The 0.18 reader from `30c1c7c` refused an actual schema-5 plan and the moved operation, listed each as
broken and left the journal bytes intact. The current reader then restored the original object.
Keep the new reader for any operation that has used secondary quarantine.

`cargo test --locked -p uni-core --test volume -- --nocapture` uses disposable seeded test paths.
The multi-volume cases require temp and Cargo test output on distinct fixed NTFS volumes.
A printed `SKIPPED` on a single volume supplies no two-volume evidence. The CLI flow, D2 fixtures,
recovery tests and the UI harness cover selection, old records, history and the reconnect dialog.
