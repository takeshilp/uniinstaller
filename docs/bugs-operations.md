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
