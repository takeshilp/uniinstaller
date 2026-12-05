# Bugs and pitfalls: operations, restore and the store

Entries of this topic since 2026-12-04; older ones of the same area are in docs/bugs.md.

## Two windows saved over each other's records of one operation
- Symptom: found while planning per-item restore, not seen in the field. A window (or a helper) that loaded an operation, acted and saved could overwrite what another window had saved in between: a restored item came back as
  removed, or a journal line was lost. Two helpers on one store were the same case.
- Cause: `OP_LOCK` is a mutex of one process, and every entry point loads the whole manifest, acts and saves it whole, so two processes interleave their loads and saves.
- Fix: `ops::lock_op(env, op_id)` takes `OP_LOCK` and then an exclusive handle (no sharing, a reparse point is not followed) on `operations\<op>\lock`, before the load, in every entry point that loads and saves an existing manifest.
  A holder in another process makes the caller retry every 50 ms for 2 s and then fail with `OP_BUSY`; the retention sweep skips a busy operation. The OS releases the handle when the process dies.
- Verified: `tests/ops.rs` `op_lock_blocks_another_holder`, `op_lock_is_taken_before_the_load` (a stale load is never saved), `op_lock_does_not_follow_a_link` (skipped where the account lacks the symlink privilege, as here) and
  `retention_skips_a_busy_operation`. Breaking the code (no file lock) fails the first two. Not seen with two real windows.

## A crash test that killed the process on a poll raced the removal it meant to precede
- Symptom: found while writing the lab step "crash right after the data was kept": a thread polling the backup folder every millisecond would kill the process, but the main thread goes on to the removal call within microseconds, so the kill could land after Windows had already been told to remove the package.
- Cause: the kill point was inferred from a side effect, not made part of the sequence.
- Fix: `RunOptions.after_keep`, a hook called in `package::remove_locked` right after the keep step; uni-lab's `remove-package --crash-after-keep` terminates the process in it, and a test sets the stand-in's `Running` value in it.
- Verified: lab run 20261205-115210 (exit 99, package still registered, `reconcile` rolled the data back) and `tests/msix_ops.rs` `running_after_the_move_refuses_and_reconcile_puts_the_data_back` (breaking the running check after the move fails it).

## Package tests share one in-flight set
- Symptom: tests that removed the same stand-in family in parallel failed with `PKG_SERVICING` at random.
- Cause: `msix::IN_FLIGHT` is per process and per family name (right for the real machine, where a family is one package), and every test fixture uses the same family.
- Fix: the removal tests of `tests/msix_ops.rs` take a per-thread turn (`Turn`); production code is unchanged.
- Verified: 17 tests pass repeatedly in parallel.

## The lab reported Windows' own per-package folder as a leftover
- Symptom: lab run 20261205-115046 FAILED rule 11 on `<ProgramData>\Packages\<family>` after the package was removed (run 115210 passed after the fix).
- Cause: Windows keeps that folder for every registered package and deletes it with the registration; the analyzer compared the before and after snapshots and treated its appearance and later disappearance as ours.
- Fix: `lab/analyze.ps1` ignores `<ProgramData>\Packages\<family>` next to the data folder of the family; Uniinstaller itself never offers or touches it.
- Verified: run 20261205-115210 PASS; any other new path still fails rule 11 (the filter names the one folder).

## Restore all sent a data item that must wait
- Symptom: found reading the GUI before it shipped, not in the field: the result screen of a removed package sent every restorable item to `restore`, including the kept data folder while its family was not registered, and the core refuses a bound request that names such an item with `PKG_DATA_WAITS` (all or nothing), so "Восстановить всё" would have failed for the whole operation.
- Cause: the screen counted restorable items from the manifest alone; whether an item can come back now depends on the live registration.
- Fix: `app.js` `pkgWaits` and `restorableNow`: the waiting data row has no checkbox and is left out of the ids of "restore all" and of the group tick; the strip offers "Вернуть данные" once `reinstall_options` says the family is registered. Purge still counts it (its backup exists).
- Verified: harness shots `pkgresult` (no checkbox, wait note) and `pkgback` (checkbox, strip button), self-test `pkgresguikeyssb`. The core refusal is covered by `tests/msix_ops.rs` `reinstall`. Not tried against a real Windows registration.

