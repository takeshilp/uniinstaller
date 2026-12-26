# Queue and update audit, 2026-12-26

Findings from the post-0.20 review. Tests used disposable fixtures, a seeded development window or mock IPC.
The [queue contract](batch-recovery.md) and [storage notes](architecture.md#storage) describe the implemented behavior.

## The same command could approve a different program

- Symptom. A queue could dispatch after a display version or hidden flag changed under the same ID and command.
  A second read of a locally saved manifest could also replace the launch after the initial comparison.
- Cause. The original comparison covered the launch but omitted program identity. Local dispatch then accepted an operation ID alone.
- Fix. Bind the identity to the GUI record and CLI preview token. Check both the live description and the operation from `begin`.
  Compare the local app, creation time, launch and forced selection again under the operation lock. Reject stale pages and route changes.
- Verification. The new replacement, hidden-entry and manifest tests first reproduced the problem on harmless stand-ins.
  They now refuse each changed operation, allow the original once and reject replay. The CLI test also exercises a stale token.

## A second window could dismiss or reuse a live queue

- Symptom. A stale copy of a queue could overwrite its record. Starting a single uninstaller beside a batch had no cross-store exclusion.
  Listing interrupted work created a lock and held it during enumeration.
- Cause. A single per-store lock covered normal execution. Closing, retrying and listing had different locking rules.
- Fix. Serialize native clients in the session and keep a separate record lock for writes, including a busy refusal.
  Reload under the locks, bind a continuation to its parent once, and probe existing locks during enumeration.
- Verification. The two-client fixture covers separate stores, a busy refusal, the record-only interval, dismissal and replay.
  `tests/batch_recovery.rs` checks stale parent copies, an unpublished child, a changed suffix and malformed records.

## The next uninstaller could start after losing the previous one

- Symptom. A missing process handle after dispatch looked like an ordinary launch refusal. Losing the helper during
  preparation could also let the loop advance. Stopping before dispatch and losing a running process lacked distinct evidence.
- Cause. Several paths returned generic errors. Manager launches opened a second process handle and started the pipe reader
  after the tool had already started.
- Fix. Start the reader first, transfer the original child handle to the waiter and check for a stop before dispatch.
  Stop the whole queue on a lost helper or lost tracking. Preserve an explicit pre-launch stop and keep old ambiguous receipts uncertain.
  The outcome screen avoids suggesting a second removal when there is no reliable observation of the first.
- Verification. `stop_after_run_table` covers the legacy errors and both kinds of stop.
  The native fixture checks pre-dispatch cancellation, a live process after timeout or stop, a full output pipe and exit codes.
  The recovery fixture distinguishes a launch refusal from lost process evidence.

## The summary contradicted a completed wait

- Symptom. In the seeded WebView, after the observed process exited the row reported that fact while the queue header still warned it might be running.
- Cause. The header used the historical stop reason. There was no distinction between the last persisted status and fresh process evidence.
- Fix. Compute the current reason in the shared summary. Show `waitEnded` after checking PID and creation time, retain the original
  journal status separately and suppress duplicate warnings. Unknown receipts cannot grant continuation.
- Verification. Checked both the window and `uni batch --json` during the wait, immediately after stopping and after natural exit.
  Reopening the repaired build on the original stopped record offered only the untouched program. No process was killed.

## An inconsistent skip hid an operation in the report

- Symptom. A skipped row with an operation ID could hide an actual run and offer continuation. A missing wait
  could look finished. A malformed ID could also print an extra line in the plain CLI output.
- Cause. The report skipped the journal lookup for skipped rows. It accepted a conflicting wait result and
  inferred an exit from the absence of running rows. The CLI printed invalid IDs verbatim.
- Fix. Read every referenced operation and require a skip after preparation to have no run or removal intent.
  Compare the queue's wait evidence with the journal. Only the last dispatched row can explain a stopped wait.
  Omit malformed IDs in plain text. The GUI rejects unknown states and shows conflicts ahead of stale skip labels.
- Verification. The conflicting skip, mismatched timeout, malformed ID and mock report checks first failed.
  The new tests also cover an absent journal, a valid skip after preparation and a reused PID followed by a skipped item.

## A fixed temporary file could redirect or interrupt a journal write

- Symptom. When a pre-existing temporary name was a hard link, saving a queue or operation modified the other name's contents.
- Cause. The old writers created or truncated a predictable sibling before renaming it.
- Fix. The shared writer creates a fresh sibling exclusively. Directory and temporary file identities are checked through open handles.
  Publish only after flushing, with replacement limited to mutable records. Use the same writer for manifests, settings, startup,
  traces, upgrade history and batch updates.
- Verification. Real NTFS hard links in a disposable fixture first failed the original-byte assertion.
  Both link names now retain the original bytes. A redirected directory is refused and an existing new-report target survives.

## Short Windows paths and a reader holding the old settings

- Symptom. The first writer revision rejected settings under an 8.3 temporary directory and returned access denied
  when a reader still held the old settings. A volume test's old temporary-name collision stopped simulating a failed write.
- Cause. The normalized handle returned the long user folder. Ordinary replacement by handle could fail with an open reader.
  A directory at the old fixed temporary name no longer blocked publication.
- Fix. Expand short components before checking the pinned location. Retry a denied mutable rename with the extended replacement flags.
  Retain ordinary exclusive access and no-replacement rules. The two-volume failure fixture now denies replacement on the actual journal
  while allowing reads, independently of the temporary name.
- Verification. The old reader saw the old bytes and a new reader saw the new bytes. A reader denying deletion blocked replacement.
  The settings and backup tests passed with the machine's original TEMP. A failed intent left the manifest and original file ID
  intact, the vault empty and implicit deletion unavailable.

## An update check could replace the approved offer

- Symptom. A delayed automatic response could supersede a manual check. The second feed read could select another package.
  A withdrawn release could leave the UI busy. Pending banner and undo actions remained accessible during installation.
- Cause. The window kept only a version text. The install step checked the feed again without binding it to the displayed result.
- Fix. Keep the approved page, request, version, URL and signature in native state. Reject a changed selection and serialize installs.
  Recheck all activity restrictions before download and after verification. Block conflicting controls during the attempt and restore
  them on refusal. A changed or withdrawn offer requires a new check. The portable guard and updater signature verification remain.
- Verification. The updater unit test changes each field independently, checks stale pages and attempts a concurrent install.
  `updatechecksb` covers out-of-order replies, controls, withdrawal and retry. A signed installation and transition remain release checks.

## An early test timer stopped a launcher before hand-off

- Symptom. The workspace run sometimes returned `Failed` in the Steam wait test while an isolated run returned `Running`.
- Cause. A fixed timer began before acquiring the process-wide operation lock. With the new pre-dispatch check,
  a stop during that delay correctly prevented launch. The test intended to stop a wait already in progress.
- Fix. Arm the timer on the launcher hand-off. For desktop and manager stand-ins start each timer after observing a
  live process. Keep the original delays, elapsed limits, stop and timeout checks. Check pre-launch cancellation separately.
- Verification. All 23 launcher tests and 14 native tests passed with 16 test threads and in the full workspace. The launcher receipt must
  say `Stopped` and the native and manager fixtures must still have a live process after the stop.

## Lockfile evidence

`cargo audit` reported three yanked Serde packages at 1.0.229. A precise update to 1.0.230 changed only `serde`,
`serde_core` and `serde_derive`. The resulting 489-package audit returned no blocking finding.
It still flagged `chrono` and `proc-macro-error` as unmaintained and `glib` as unsound. A reverse dependency check
for each under `x86_64-pc-windows-msvc` showed no Windows normal, build or development path in this workspace.
Do a fresh audit at release time.
