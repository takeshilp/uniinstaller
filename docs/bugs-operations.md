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
