# Per-item restore

Roadmap item 2a (owner, 2026-12-04): restore single items of an operation, on the result screen and in History's operation view, not only the whole operation.
Built in slices on the branch `claude/per-item-restore`: the per-operation lock, the model and statuses, the core, the helper request and Tauri commands, the GUI, the lab.

For the 0.17 history filters, preflight, actual outcomes and retention decision, see [Recovery](recovery.md).

## Rules
- **The call is bound to what the user saw.** `ops::restore_items(env, op_id, &[SeenItem { id, at_ms }])`. The core refuses the whole call with `RESTORE_CHANGED` when any stored record's `at_ms` differs (also when one id is
  sent twice with two stamps). `apply` makes `at_ms` strictly grow (`max(now, old + 1)`), so a replaced record cannot keep its stamp. `RESTORE_NONE` (empty list), `RESTORE_UNKNOWN` (not in the operation, or no backup).
- **Needs are enforced, uses are a hint.** `ops::restore_links(env, op, ids)` is read only. `needs`: an item that lies in a container (a folder for a path, a key for a key, a value or a revert) that is an open item of the
  same operation and is absent now must be restored with it, transitively. A container that exists is never pulled and never merged into (a file goes into the folder that is there now). `restore_items` refuses a request
  that leaves a need out (`RESTORE_NEEDS` plus the ids). `uses`: a chosen service or task whose program file lies in a path item that stays removed; the GUI shows it, the core does not refuse. Shortcuts that point into a
  still-quarantined target are not flagged (the target is not stored).
- **Journal first.** One intent save marks every chosen item (`restore` cleared, `restore_ms` = now) before anything is touched. An outcome other than `Restored` is saved at once, `Restored` outcomes ride on the final save.
  If the manifest cannot be written, nothing is touched (`restore_refuses_when_the_journal_cannot_be_written`).
- **Order.** `restore_rank`: paths shallow first, then keys shallow first, then values and reverts, then services and tasks; ties by record index descending. The order does not depend on the request.
- **`Restored` is final.** `restore` (all, unbound: lab, tests, `Request::Restore`) and `restore_items` skip it. Removing a restored item again needs a new operation.
- **Settled with a key.** After a key is restored, open value and key items inside it that compare equal to their backup become `Restored` ("came back with its key"), by comparison only.
- **Interrupted restore.** An item with `restore_ms` set, no `restore` and a backup. `recover_interrupted` (read only; at the start of `restore_locked` and in `purge_loaded`) settles a path item as `Restored` ("restored before an
  interruption") only when its payload is gone and the object at the original path has the saved payload ID or a matching ID from a legacy plan that predates the item. Registry, service and task items settle when they are restored again.
- **Status.** A mixed operation is `PartiallyRestored` with `SOME_RESTORED`; `restore_done(op)` (every item with a backup has an outcome) gates `close_and_retry`, `remind_after_reboot(on)` and the GUI's locks strip.
  The restart marker is kept in a mixed operation (restoring some items does not cancel the request to retry the locked ones after a restart) and cleared only when `restore_done` holds after a restore.
- **[Secondary quarantine](volume-quarantine.md).** Check the volume and vault first. Reopen the original parent
  by identity and require a free name. An occupied directory is a conflict, even if it is empty.
  No secondary directory merge or empty ancestor creation is permitted. A disconnected drive blocks a restore
  of that selection. After reconnect, check again. A separate available item can still be selected on its own.
- **Legacy no-copy items.** A path deleted without a copy (`ItemRecord.noCopy`, docs/no-copy.md) has no backup: it is in no restore list, and `restore_done` ignores it. When everything else is restored the operation is `PartiallyRestored` with `NO_COPY_LEFT` (never `Restored`); an operation of only such items offers no restore at all (`uni restore` exits 2 with "N item(s) were deleted without a backup and cannot be restored", `uni history` prints the same line). They never age out a backup (`retention_from` needs a restorable item).
- **Locking.** Every restore write takes the per-operation lock. A second writer gets `OP_BUSY` after 2 seconds.
  The read-only check does not create a lock file or settle an interrupted operation.
- **Helper.** `Request::RestoreItems { op_id, items }` still carries IDs and stamps only. Tauri `restore` and `restore_check`
  both take `op_id`, `protected` and `items`. A changed store or an ambiguous ID is refused.
  Only the write may call the helper. It checks stamps in its own protected store as described in [elevation](elevation.md).

## GUI (`ui/app.js`, `ui/strings.js`, `ui/styles.css`)
- The selection stores `{ opId, protected, items }`. `rselOf(op)` drops a different store, operation, changed timestamp or ineligible item; `restoreDone(op)` and `interrupted(op)` mirror the core;
  `seen(ids)` binds ids to the shown records' `atMs`.
- Rows: with two or more restorable items each restorable row has a checkbox (`data-act="rtoggle"`) and the other rows keep its place (`.chkgap`); a group with two or more restorable rows has a tri-state head box
  (`rtoggle-group`, `data-indet`). The whole list is one roving Tab stop (`#reslist`, `data-rove`): arrows, Home, End, PgUp, PgDn; Space toggles (the browser's own checkbox behaviour); Ctrl+A ticks every restorable row of the group
  the focus is in; Esc clears the choice first (before going back). An interrupted row shows the pill "ПРЕРВАНО".
- The bar distinguishes a selection from the full set of recorded backups. The subtitle counts records marked restored.
  The [recovery panel](recovery.md#identity-and-outcomes) separates removal results, current problems and the next step.
- `restore-check` only inspects the selection. `restore`, `restore-sel`, `restore-resume` and `pkg-restore-data` check first.
  A mixed answer lets the user recheck or explicitly choose the ready subset. Required containers and optional executable
  links still use the related-items dialog. Escape preserves the user's selection when dismissing either dialog.
- If the write refuses the selection, the operation is read again with `load_op` and the error stays in the banner.
  A stale read cannot submit new records on behalf of an old choice.
- Interrupted strip: "Возврат был прерван ..." and "Продолжить возврат" (hidden after a purge). Purge dialog: "Уже возвращённые объекты останутся на месте." for a mixed operation, a warning for an interrupted one.
- Gates in the GUI use `restoreDone(op)` (the locks strip and `loadLocks`), not the status text.
- An item removed without a copy (`noCopy`, a leftover on another local NTFS drive; docs/no-copy.md) shows the result pill "УДАЛЕНО БЕЗ КОПИИ" and has no restore box: there is nothing to restore. A lifted blocked row that was deleted with a copy is an ordinary restorable row.

## Checks
- Tests: `crates/core/tests/restore.rs` (one file, 16 tests: one file leaves the rest, refusals change nothing, replay is a no-op, links table, a value needs its absent key, a present key is not pulled, a key restore settles
  the values inside, a file needs its absent folder (an alternate stream and the hidden attribute survive), interrupted restore settles, all chosen are marked before acting, purge after a partial restore, service and task one by
  one, a never-restored manifest stays byte-identical, order does not depend on the request, a read-only manifest refuses, and the 300-item cost); `tests/ops.rs` (lock and `at_ms` tests); `tests/helper.rs`
  `restore_items_through_the_pipe`; `tests/handlers.rs`, `locked.rs`, `backups.rs` (one test each). Proven by breaking the code: skipping the lock file, the `at_ms` check, the needs check, the skip of `Restored` (both places)
  and the intent save each fail the matching test.
- Cost (release): `restore_items` of 300 items takes 291 ms (313 KB manifest, two saves).
- GUI harness (outside the repo, kept by the owner of the work; docs/ui.md "Screenshots"): mocks `rsel0 rsel1 rsel2 rlinks rmixed rintr rpurgeintr rbusy rhist` and the self-test `reskeyssb` (one Tab stop, arrows, Ctrl+A per group,
  Esc clears, a tick keeps focus, the group box, the bound request, the links dialog and its Esc). Shot dark, light, forced colors and 900x620 (contact sheets looked at). A synthetic key event cannot press Space, so Space is the
  browser's own click on a focused checkbox; the test clicks the focused box instead.
- Lab: `nsis-machine-svc` (rule 25): the helper restores the service and the task with `RestoreItems`, then the rest with `Restore` (docs/lab.md). Run 20261204-205835: PASS.

## Shortcuts (also in docs/shortcuts.md)
1. `restore_links`: needs cover containment only (folder, key); uses cover service and task program files only. Upgrade: store a shortcut's target at scan time and add a `uses` link.
2. `recover_interrupted`: only path items are settled from the disk. Upgrade: compare captures.
3. `is_final`: a restored item is final for its operation. Upgrade: let `apply` take such a record and journal a new backup.
4. `lock_op`: a holder longer than 2 s makes the other window answer `OP_BUSY`. Upgrade: a wait with a cancel button.
5. `restore`: the unbound restore-all stays for the lab and `Request::Restore`. Upgrade: drop it once the lab uses `RestoreItems`.
6. `restore_system`: a service restored while its program file is still in quarantine skips the owner check; elevated restores read only the protected store. Upgrade: keep the owner SID in the backup.
7. `restore_locked`: every save rewrites the whole manifest (two saves per call at best). Upgrade: with the journal-size shortcut in docs/shortcuts.md.

## Rescan of a finished operation
`ops::scan_leftovers` has no status gate: for a `done`, `partial` or `restored` operation it replaces `op.plan` and keeps `op.items`, so what the program
or Windows left later (or what a newer build knows how to find) is offered again; `apply` appends the new records (the locked-retry path does the same).
It is refused with `RESCAN_UNSETTLED` while any item is `InProgress` or has an interrupted restore (apply and restore settle those first). A target that
was removed and came back keeps its id and stays final (shortcut 3). An earlier item's `size` falls back as the `ItemRecord.size` shortcut in `ops.rs` says.
GUI: the result screen (History opens it too) shows "Искать остатки снова" for these statuses. Tests: `tests/rescan.rs`.

- The data folder a package removal kept (`ItemRecord` of the family folder) is restored only into an installed, idle app: not installed, `restore` leaves it open and `restore_items` of it refuses with `PKG_DATA_WAITS`; a folder already there is swapped aside (`ItemRecord.displaced`), never overwritten (docs/store-apps.md, "The operation (S5)"). Reinstalling the app is `ops::reinstall_package`, not a restore.
