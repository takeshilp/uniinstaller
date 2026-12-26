# Backups: deleting an operation's backup

## What a backup is
Everything an operation needs to put its changes back: the quarantine folder `q\<n>_<name>` of the operation, any verified
[secondary slots](volume-quarantine.md), each item's
`reg_backup` (registry key, value, service or task backup), a revert's kept previous value, and the registry data inside the plan. A backup is
removed by the user, per operation (`ops::purge`), or by the start-up sweep after 90 days (section "Retention" below); there is no size policy
(shortcut in docs/shortcuts.md).

## The size
`ItemRecord.size` (additive, `serde(default, skip_serializing_if)`) is the scan size of the payload, written with the journal record of a path
item. `ops::backup_bytes(op)` sums it over items whose payload is still listed (`quarantine` or `volumeBackup` set, `restore != Restored`), with no disk access, so
History can show a number per row (`OpSummary.backup_bytes`). The result screen and the dialog get it through the transient
`Operation.backup_bytes` that only the GUI's `mark()` sets (never stored, never in a report). Limits (`// shortcut:` in `backup_bytes`): a record
written by an older build has no size and falls back to the current plan's candidate size (0 after a rescan replaced the plan); a payload changed
in quarantine or partly merged back by a restore is counted whole. A walk of `q` was rejected: History needs a number per row.

## Deleting it (`ops::purge`)
- **Keeps the record.** New stored field `Operation.backup_deleted: Option<u64>` (JSON `backupDeleted`, absent otherwise: normal manifests stay
  byte-identical, no schema bump). Kept: ids, paths, evidence, statuses, sizes, the native run, the Windows Installer list. Deleted: the `q`
  folder, the verified secondary payloads, every `volumeBackup`, `quarantine` and `reg_backup`, a revert's kept data, the registry data of the plan (`strip_plan`), `empty_dirs_removed`.
- **Which operations.** Any whose record lists a backup (`has_backup`) or whose `q` exists. Refused: nothing to delete (`PURGE_NOTHING`), a `q` that is
  not a plain folder at exactly its own place (`BACKUP_ALIASED`), and the usual `guard` (debug builds: sandbox only; elevated: protected store only).
  It takes the per-operation lock (`lock_op`: `OP_LOCK` and the operation's lock file, `OP_BUSY` after 2 s), so it never interleaves with an apply or restore, here or in another window. Interrupted items (`InProgress`)
  are closed first with `recover_in_progress` (an action that did not happen has nothing in `q`), and interrupted restores (`restore_ms` set, no outcome) with `recover_interrupted` (docs/restore.md). Partially restored, locked or access-denied items
  do not block it; the restart reminder is cleared.
- **Never a path from the manifest.** The deletion root is `op_dir(env, id)\q`, computed from the validated id. Quarantine paths in items are only
  cleared. Before anything changes, `paths::is_plain_dir_at(q)` opens `q` as itself (`OPEN_REPARSE_POINT`): it must be a directory without a reparse
  tag whose handle's final path equals that path, so a junction at `q`, at the operation folder or above, an 8.3 alias or a file named `q` is
  refused. Then `std::fs::remove_dir_all(q)`.
- **Secondary slots.** Before committing a purge, verify every named drive, vault and payload. On failure
  keep the journal and backups, including registry data. After the decision, save each slot's purge intent
  before deleting it. A retry rechecks the storage and can finish an already removed slot. The [same rules](volume-quarantine.md#journal-and-failures)
  apply to expiry. Keep unrelated objects and the vault itself.
- **Order (journal first).** (1) checks; (2) if not marked yet: `recover_in_progress`, `recover_interrupted`, set `backup_deleted`, clear `continue_after_reboot`,
  recompute the status, **save**; (3) retire secondary slots then `remove_dir_all(q)`; (4) clear the fields, **save** (no status recompute: `Restored` and `PartiallyRestored`
  depend on the fields just cleared).
- **States.** Normal (`backup_deleted` None); **unfinished** (`backup_deleted` Some and the record still lists a backup: a crash, or a delete error
  between (2) and (4)), left only by running `purge` again, which does not mark twice; **deleted** (marked and nothing listed). Restore is refused as
  soon as the mark is saved: a half-deleted folder would come back as "Restored". Error 5 (an ACL) gives `PURGE_DENIED`: delete the operation's `q`
  folder by hand (as administrator for an operation made with rights) and finish; finishing with `q` gone only clears the fields. Other errors (32: a
  held file) give `PURGE_FAILED` plus the OS text: close the program and finish.
- **A marked operation is closed.** `scan_leftovers`, `apply` and `apply_seen`, `close_and_retry`, `remind_after_reboot` (on and off) and `restore`
  refuse with `PURGED`.
- **Protected store.** `Request::Purge { op_id }` -> `ops::purge` on the protected store (ids only, `deny_unknown_fields`, `PROTO` stays 1: the variant
  is additive and the GUI refuses a helper of another version). An elevated GUI purging a user-store operation is refused by `guard`. Threat model:
  docs/elevation.md (`Apply` then `Purge` removes for good whatever the helper's scan offered without a hard block).

## Retention (automatic deletion, 90 days by default)
Owner's decision 2026-12-04: backups older than 90 days are deleted automatically, irreversibly, without a question. Since 0.5 the switch and the
period are settings (section "Settings file" below); the defaults are the old behaviour: on, 90 days. Built on the purge body: `purge` is `guard` + `valid_op_id` + `lock()` + `load` + `purge_loaded`, and the sweep
calls `purge_loaded` for each due operation, so every purge guarantee above holds (journal first, `q` found by id, alias check, unfinished state).
- **When.** `ops::retention(env, other, now)` runs once per app start: the UI's `init` calls the Tauri command `retention_run`, which runs on a blocking
  thread, so the window never waits. Not on opening History, not after operations, no timer: a window left open for days is swept at the next
  start. `now` is injected (tests use no real clock).
- **Other instances.** `retention_run` first calls `native::other_instance_running()` and does nothing while another process with this exe's image
  name runs (a second window, the helper of another window, a window started as administrator), or when the Toolhelp snapshot does not list our own
  pid (when in doubt, delete nothing). The per-operation lock now covers a save of the same operation by another window; this check stays so that a second instance never sweeps at its start; the pure rule is
  `native::other_instance(procs, own_pid, own_dir, own_exe, dir_of)`: since 3r it is by folder (`uniinstaller.exe` and `uni.exe` next to the running exe count; a process whose path cannot be read counts as another instance, in doubt). A second instance started during the sweep (seconds) still races (shortcut).
- **Age.** Measured from the last change of the record: the latest of the manifest's write time (every `ops::save` writes `.tmp` and renames it, so
  it moves with each save, a restore included), `created_ms`, every `ItemRecord.at_ms` and every `restore_ms`. Due only when `now` is strictly more than the period
  (`DAY_MS` times the days in use; `RETENTION_MS` is the 90-day default) after it; a time in the future never makes an operation due and nothing overflows. A record with `created_ms` before
  2026-11-01 UTC (`CLOCK_FLOOR_MS`, earlier than any record of this program) was written with a wrong clock and is never due. History shows the
  creation date, so a backup may go later than "date + 90 days", never earlier. An unreadable write time means skip (fail closed).
- **Eligible** (`retention_from` for the state, `retention_due` with the period, both pure): something can still be restored (an item with `quarantine` or `reg_backup` whose `restore` is not
  `Restored`), not `Running`, no restart reminder (`continue_after_reboot`), no `InProgress` item and no interrupted restore (both crash-resumable), unchanged for 90 days. That
  covers Completed, CompletedWithWarnings, PartiallyCompleted, Failed with a backup (Locked, AccessDenied, Failed, Changed and Blocked items were never
  moved into `q`, they do not block) and PartiallyRestored. Plus any **unfinished** purge (marked, still listing a backup), whatever its age.
  **Never:** a fully restored operation, nothing listed (AwaitingReview, an empty Failed), already purged, Broken manifests, anything while another
  process of the exe runs. Batch records, plans, reports and trace journals are never touched; a batch never applies, so its operations age like any
  other.
- **Per operation, under the lock.** Ids are read from the operations folder (the `history` filter), then for each: the settings of both stores are
  read (`settings::effective`, **before** the lock, so a slow settings file never holds `OP_LOCK` and an "off" saved while the sweep runs stops the next
  operation; a change between the read and the purge of one operation applies from the next one), then `lock()`, `load`, the manifest's
  write time, `retention_due`, and if due the summary row is taken (before the purge, so `backupBytes` is what is freed) and `purge_loaded` runs. The lock
  is held for one operation at a time, so an apply or restore in this process waits for at most one purge, and the decision is made on the record as it
  is under the lock (a restore that finished a moment earlier has rewritten the manifest, so the operation is no longer due).
- **Off.** With automatic deletion off (the effective value, see below) the sweep deletes no backup by age; it still finishes an **unfinished
  purge** (marked, still listing a backup): that is not an age decision, and the record can neither be restored nor cleaned any other way.
- **Result.** `Retained { days, purged, failed }` (`OpSummary` rows, transient, never stored). `days` is the period in use for what was deleted; it
  stays `None` while nothing was deleted (so an empty sweep equals `Retained::default()`) and when only unfinished purges were finished with
  automatic deletion off (the banner then names no period). `failed` holds the operations whose purge returned an error: a
  held file or an ACL leaves the unfinished state (restore is already refused, History shows "удаление копии не закончено") and the next start retries
  and finishes it; `BACKUP_ALIASED` deletes nothing and is reported each start. A kill mid-way leaves an unfinished purge that the next start finishes.
  A second sweep finds nothing. Whether a deletion was automatic is not stored.
- **Protected store.** The start-up sweep touches the process's own store only (`guard`): an elevated GUI sweeps the protected store at its start (and
  only when no other process of the exe, for example a helper restoring from that store, runs) and never the user store; a GUI without rights skips
  protected operations and never starts the helper. An elevated GUI whose protected store failed to open keeps the user store and is refused by `guard`.
  **Option B (0.13): the helper sweeps at the end of its session.** In `helper::serve`, when the client leaves cleanly (the pipe closes; never after a
  protocol error) the helper calls `helper::sweep_at_end` -> `ops::retention(protected env, user env, now)` before it exits. It is not a request: no
  protocol change, no reply (the client is gone), nobody waits for it and no client lock is held. It is never run at the grant: a grant made to restore
  or apply an old operation must not purge it first (the restore would be refused `PURGED`); a restore or apply in the session rewrites the manifest, so
  that operation is no longer due at the end. The user store's settings file is read as for the elevated GUI (the safer of the two applies: a link or
  an oversized file is "off"). The sweep is skipped, and changes nothing, when another instance of the program runs: `native::other_instance` with the
  helper's pid, the client's pid (which may be gone) and every process below either of them (the GUI's `--sig-worker` children) counted as own; a
  second window (also one started by Explorer's `--open-path`), a `uni.exe` or another GUI in the folder is another instance, as for the start-up sweep.
  A skipped sweep has no flag to lose: the next session's end tries again. Result: History shows "копия удалена" at the next look (`histDueAdmin` says
  "удалится после следующей работы с правами администратора" until then); there is no banner (shortcut at `sweep_at_end`). A machine shutdown during the
  sweep leaves an unfinished purge, which the next sweep finishes. Tests: `tests/helper.rs` (`an_overdue_backup_goes_when_the_client_leaves`,
  `a_restore_in_the_session_is_not_swept_first`, the protocol-error, off, user-store and skip cases), `native.rs` `other_instance_table`.
- **First start after the update.** Every backup already past the limit goes at once, and the banner lists them. The protected store follows at the
  first helper session that ends in the new version: every protected backup past the period goes then, with no banner. Release text: "Резервные копии
  операций, выполненных с правами администратора, теперь тоже удаляются через заданный срок (по умолчанию 90 дней): после первой же работы с правами
  администратора в новой версии удалятся все такие копии старше срока. Если они нужны, восстановите их до этого или выключите автоматическое удаление
  в настройках." Say also that old backups are deleted at the first start after the update.
- **GUI.** After the sweep, when it deleted or failed anything, an info banner (lowest priority, below the batch banner): "Удалены резервные копии
  операций, которые не менялись больше N дней: <up to three program names> и ещё N (освобождено около <size>). Восстановить их больше нельзя." (with
  `Retained.days` null: "Завершено удаление резервных копий, начатое раньше: ..."), and, when
  some failed, a second sentence with their count; buttons "История" and "OK". History rows already show "копия удалена" and the result screen the
  "Резервная копия удалена" strip; an open History list or result screen is reloaded when the sweep touched it.
- **Tests.** `ops.rs`: `retention_due_table` (the boundary, future times, overflow, the clock floor, each in-flight state, restored and partly
  restored, purged and unfinished) and `retention_decides_under_the_lock`; `native.rs`: `other_instance_table`; `tests/backups.rs`:
  `retention_deletes_only_due_backups` (a Broken folder next to due ones, a junction in a due `q`, byte-identical untouched manifests),
  `retention_is_idempotent_and_finishes_a_kill`, `retention_retries_a_held_file`; `tests/ops.rs` the debug guard. Proven by breaking the code: `>=`
  instead of `>` fails the table, dropping the lock fails the lock test, dropping the own-pid check fails `other_instance_table`.
- **Lab.** Not run, not needed: no new primitive (the sweep calls the purge body that the lab already ran on a real protected store), the helper is
  unchanged, the rest is decision logic covered by fixtures.

## Settings file (switch and period, 0.5)
`uni_core::settings`, one file per store: `<store data folder>\settings.json` (the user data folder; `<ProgramData>\uniinstaller\<SID>\` for the protected
store, the sandbox's `pstore` stand-in). It sits next to `operations\`, inherits the store's DACL and is read by this and later builds only.
```json
{ "backups": { "autoDelete": true, "days": 90, "changedMs": 1796000000000 } }
```
- **Format.** A top-level object with a `backups` section (later settings join the same file); every field optional (the defaults are on, 90, 0); unknown
  top-level fields are kept on write. `changedMs` is used only for the compare-and-set of a write, never to merge the two stores.
- **Reading** (`settings::read`): a missing file or store folder is `Missing`. The file is opened as itself (`FILE_FLAG_OPEN_REPARSE_POINT`) with the
  default share mode (read, write, delete: a writer's rename over it never fails because a reader has it open) and must be a plain file with **one hard
  link** (an elevated reader is never pointed at an admin-only file through a link) of at most 64 KB; else `Corrupt(Link | Size | Io)`. Text that does not
  parse is `Corrupt(Parse)`, a wrong type `Corrupt(Type)`, a `changedMs` above 2^53 (JavaScript would round it and the compare-and-set could never match)
  `Corrupt(Clock)`. `days` below 7 is raised to 7 and above 3650 lowered (a hand edit or a later build). The reason is a fixed code (`Why`), never serde's
  text, which would echo the file. **Corrupt means off** for the store it belongs to (fail closed).
- **Merge of the two stores** (`settings::effective`): the safer of the two wins. The order is off, then the longer the period (`rank`). A store
  without a file has no opinion (most people never have a protected file); an unreadable one is off. `safer` is a maximum over a total order, so a
  file of one store can only delay or stop a deletion in the other, never bring it forward: the elevated sweep may read the user-writable user-store
  file because of that. Turning it safer from either window applies to both stores with one write; a shorter period or turning it on takes effect in a
  store only when both files allow it.
- **Writing** (`settings::set`), under `settings.lock` (`ops::hold_lock_file`, 2 s, else `SETTINGS_BUSY`; the process mutex `OP_LOCK` is not taken):
  `ops::guard` (debug builds: sandbox only; elevated: protected store only), `days` in 7 to 3650 else `SETTINGS_DAYS` (never clamped on write), the
  store folder is created, the file is read again and its `changedMs` must equal `seen_ms` (0 for a missing or unreadable file) else `SETTINGS_CHANGED`,
  a **less safe** value (turning it on, or a shorter period) than the own file holds needs `confirmed` else `SETTINGS_CONFIRM`.
  The [record writer](architecture.md#storage) publishes the file with `changedMs = max(now, stored + 1)`.
  With the monotone merge that one check is exact for both stores.
- **Helper.** `Request::SetBackupSettings { seen_ms, auto_delete, days, confirmed }` writes the protected store's file (docs/helper.md); the
  unelevated side reads that file without the helper. An elevated window writes only the protected file and never the user store's.
- **Older builds** ignore the file and delete after 90 days: a downgrade with "off" or "365" set deletes sooner. Release text: the stored period applies
  from the first start of 0.5; a downgrade ignores the settings.
- **History row marks.** [History](recovery.md#retention-and-the-hold-decision) shows each store's effective policy and
  calculates a date from `OpSummary.retention_from_ms` and its period. Past-due rows and rows due within seven days share
  the expiring filter. A paused or unknown age has no date. The sweep still recalculates eligibility under the lock.
  See the [hold decision](recovery.md#retention-and-the-hold-decision) for the downgrade constraint.
- **Tests.** `settings.rs`: `rank_and_less_safe`, `effective_table` (own Missing, Ok, Corrupt against every other state; catches Corrupt read as the
  default, `min` for `max`, a missing other store read as the default), `read_table` (each Corrupt reason, the floor and the ceiling, 64 KB, a second hard
  link, a symlink where the account may make one, no file text in a reason), `set_is_exact_for_both_stores` (the critic's grid: `set` without
  `confirmed` succeeds exactly when the own file does not get less safe, and then neither store's effective value does). `ops.rs`:
  `retention_due_table` with 7, 30 and 365 day rows (catches `RETENTION_MS` used instead of the period), `retention_from_is_none_for_each_ineligible_state`.
  `tests/backups.rs`: `retention_respects_the_period`, `retention_off_deletes_nothing` (own off, other off, own corrupt, other corrupt, plus a control that
  deletes), `retention_off_still_finishes_an_unfinished_purge`, `retention_rereads_per_operation` (an "off" saved while the first operation's lock is
  held stops the rest; catches a read once per sweep), `settings_set_rules`, `settings_lock_serialises_writers`, `reader_does_not_block_writer`,
  `history_marks_when_a_backup_starts_to_age`; `tests/ops.rs` the debug guard for `settings::set`; `tests/helper.rs` `backup_settings_through_the_pipe`;
  `src-tauri` `settings_dest_table` and `backup_view_merges_the_stores`. Proven by breaking the code on 2026-12-09: Corrupt read as the default fails
  `effective_table` and `retention_off_deletes_nothing`; `min` for `max` fails `rank_and_less_safe`, `effective_table` and the grid; `RETENTION_MS` for the
  period fails `retention_due_table` and `retention_respects_the_period`.
- **GUI** (settings popover, group "Резервные копии"): the total of the backups of both stores (from History; "считаем…" until it loads), "Открыть в
  Истории", a checkbox "Удалять старые копии автоматически", a period of 30, 90, 180 or 365 days (the core takes 7 to 3650; 30 is the shortest offered
  because a clock that runs ahead by the period deletes everything at once), the note that nothing is deleted at save time but at the next start,
  and "Сохранить". Strips: the other store keeps it longer or off (with "Сделать так же" while the helper is on), an unreadable own file, an
  unreadable other file (each names the store and the way out, the fixed reason code behind "Подробнее"). A less safe save (turning it on or a shorter
  period, decided over every store the save writes) asks first in a dialog over the popover: the rows of both stores that become due at the next
  start (count and size), or that nothing changes now because the other store keeps it longer. A save writes the own store, then the protected one
  through the helper when it is on; an error of the second write is told ("Сохранено для этого окна; для операций с правами администратора — нет: ...")
  and the view is reloaded after every outcome. The Tauri commands are `backup_settings` (read) and `backup_settings_set` (a store, `seenMs`, the
  value, `confirmed`; it answers the fresh view or an error text, and the UI reloads the view after both). UI rules: docs/ui.md.

## What the std probe showed (rustc 1.100.0, 2026-12-03)
`std::fs::remove_dir_all` deletes read-only files, a read-only folder and hidden+system files; a junction directly in the root or two levels down in
a payload folder is deleted as a link and its target is untouched; a root that is itself a junction is deleted as a link; a hard link in the tree to
an outside read-only file is removed while the outside file keeps its content and its attributes (0x21 before and after: std uses the
ignore-read-only disposition and does not clear the attribute); a file held open without delete sharing stops it with os error 32 after other
entries were deleted; one held with delete sharing does not. A file symbolic link could not be created without the privilege (not probed). Documented
behaviour: it does not follow symbolic links or junctions and resists swaps during the walk (the CVE-2022-21658 fix, Rust 1.58.1;
https://doc.rust-lang.org/std/fs/fn.remove_dir_all.html). This matters most in the protected store: payload folders keep their original ACL and may be
writable by the user (shortcut "Payload ACL" (6) in docs/elevation.md), the classic setting for an elevated arbitrary delete. No ACL is ever changed.

## Compatibility
Both new stored fields are additive. An older build lists a purged operation with nothing to restore and ignores the mark, so do not continue an
operation whose purge did not finish in an older build.

## Tests
`tests/backups.rs` (each its own fixture): the record and the History row survive and the size survives a rescan; a tampered manifest path, a junction
in `q` and one two levels down in a payload, hard links to an outside read-only file and a file symlink (skipped when the account lacks the privilege)
never reach anything outside the operation folder; an aliased `q` or operation folder is refused and changes nothing; a held file leaves the unfinished
state and finishing works; a crash after the journal and a `q` deleted by hand are finished; an `InProgress` item is closed first; the restart reminder
is cleared. `ops.rs` unit test `purge_waits_for_the_operation_lock`; `tests/helper.rs` `purge_through_the_pipe` and the user-store refusal;
`tests/ops.rs` the debug guard, the 0.1.1 manifest and the History row fields. Proven by breaking the code: deleting the manifest's paths, a
junction-following delete and removing the alias check each fail the matching test.

## GUI
- The button "Удалить резервную копию" sits on the result screen (History rows are themselves buttons). It shows while something can still be restored (`restorable(op)`)
  or a purge is unfinished (then it reads "Завершить удаление копии"); a fully restored operation shows none. Both labels open the same confirmation dialog:
  the size (`Operation.backup_bytes`, set only by `mark()` in `src-tauri`), "cannot be undone", Cancel focused (button and Escape cancel). A partly restored operation adds "Уже возвращённые объекты останутся на месте." (the restored items are not touched: only the backups of the open ones go), an interrupted one a warning that deleting the copy ends the interrupted restore, and what came back only in part stays as it is, without a copy. `purge_backup` runs
  `ops::purge` here or through the helper (`Request::Purge`) for an operation of the protected store; an elevated GUI purging a user-store operation gets the
  `ELEVATED_USER_STORE` refusal, and a GUI without rights gets the "grant rights" error for a protected one (the same routing as restore).
- After a purge the screen shows an info strip ("Резервная копия удалена ..."), no restore, retry or search buttons (`restorable`, `retryable` and `scanLabel` are empty
  for a marked operation, `loadLocks` and the locks strip are skipped), and "К списку программ". An unfinished purge shows a warning strip with the manual way out
  and an "Открыть папку" button for the operation's folder (`opFolder`: the window knows its own store only), and the error banner of the failed call stays
  (the screen is read again with `load_op`); the banner is cleared when a later purge starts.
- History rows show "копия N КБ", "копия удалена" or "удаление копии не закончено" next to the date and the count (`OpSummary.backupBytes`, `hasBackup`, `backupDeleted`).
- Verified 2026-12-03 in the sandbox GUI (ПЕСОЧНИЦА pill, UI Automation, window screenshots) at 1180x800 and 900x640: the bar with three buttons, the dialog, cancel
  by button and Escape, an unfinished purge (a payload held open from a PowerShell I started: os error 32, Russian banner, warning strip, no restore button), finishing
  it after releasing the file (`q` gone, `manifest.json` still there, banner cleared), the History row, a fully restored operation without the button, two quick
  clicks on two History rows (the second operation is shown). Not verified: the purge through the helper and the "grant rights" error (granting rights, even the
  sandbox's non-elevated child, was refused for the agent that ran this walk; the pipe is covered by `tests/helper.rs`).

## Lab
One affected scenario, `force-portable` (rule 24, docs/lab.md): after its restore a second forced operation of the same path is applied (4 payloads moved into the
guest's protected store) and purged with `uni-lab purge`, the same `ops::purge` the helper dispatches. Run 20261203-215548: PASS, 7 leftovers found, 0 false
deletions, restore ok, `q` removed, `backupDeleted` set, nothing listed, the system outside the protected store unchanged between `s6` and `s7`. Not proven there: the
pipe (covered by `tests/helper.rs`), an Administrators-only payload ACL, Defender or another program holding a file during the delete.

## Deferred
A size policy, a grace period with a notice before the deletion, a "delete now" button after a shorter period is saved (the deletion waits for the next
start), a notice at the next start for what the helper's end-of-session sweep deleted, a timer while the app stays
open, marking a deletion as automatic in the record, deleting a whole record, purging a Broken operation (its manifest cannot be read: delete the folder by
hand), purging several operations at once, exact on-disk sizes, cleaning `plans\`, `reports\`, batch records and trace journals, dropping the Windows
Installer list of a purged record, a purge through the real pipe in the lab.

- Package operations (docs/store-apps.md, "The operation (S5)"): purge and the 90-day retention refuse an operation whose kept data is the only copy (`PKG_UNSETTLED`, `ops::is_unsettled`); purge also deletes the `displaced` folder of a data swap with the rest of `q`.
