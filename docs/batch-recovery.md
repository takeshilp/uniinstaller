# Preview, progress and recovery for 0.21

These are local development changes. See [the underlying batch rules](batch.md) for per-program review, shared files,
backup ownership and the stop table. A queue can start a program's own removal. Cleanup still requires a separate
review and confirmation for each program.

## Preview

`batch::prepare` reads the selected IDs in order, discards duplicates and shares one registry inventory within that read.
The GUI and `uni prepare` use the same `BatchEntry.preview`. The entry also carries the command, exclusion and chosen route.

| Field | What the user can rely on |
| --- | --- |
| `method` | Chosen native route, recognized installer family, Steam, Store or specific manager. An ordinary uninstaller may be unidentified. |
| `quiet` | Whether a supported command is available, a manager controls it, it is inapplicable or none is known. No invented vendor flags. |
| `rights` | Current user, elevated, may prompt, needs an administrator or unknown. A helper owning the backup does not elevate a desktop command. |
| `interaction` | Installer dialogs, launcher confirmation, system or manager UI. Quiet mode can still prompt. |
| `restart` | Possible for a known route or unknown. Neither value promises an uninterrupted run. |
| `sharedHint` | A positive name heuristic raises a warning. A negative result gives no permission to remove shared files. Null means no evidence. |
| `packageWarning`, `managerRefused` | Known Windows refusal hint and the existing reason for an unavailable manager route, when applicable. |

A manager-only row without an allowed tool is excluded. A mapped program can still show its own native command.
The actual manager revalidates the tool, command and rights. A changed or unavailable manager never falls back to another
command while the queue is running. Windows packages are bound to their full package name.

The GUI retains one native preview for the requesting page. Reordering or changing manager routing reads again and
clears the hidden-component, quiet and discard-data choices. Changing helper availability requires another preview.
The CLI checks its own [prepare token](cli.md#the-token-file). Both clients bind the program identity and launch.
The comparison digest covers the app, key, displayed name and version, publisher, installation, scope and warning flags,
plus the package or selected manager identity. It is an equality check. It cannot authenticate a record or supply a command.

## Execution

1. Create a new record without replacing an existing name. Persist a program's operation ID before launching it.
   Unreadable records, replayed IDs, consumed parents and mismatched approvals cannot start a second run.
2. Hold the record lock, store queue lock and session mutex. Compare each live identity and command against the
   confirmation, then compare the result of `begin`. For local dispatch the same operation lock protects the final
   manifest comparison and execution. For the helper route the desktop command comes from the approved in-memory operation.
3. Events belong to one page and request. `batch-progress` advances the index and sends the previous row once.
   `batch-wait` reports preparation, Windows Installer or winget contention, startup, a package, Steam, observed processes,
   an observed window or recording. Timestamps for the live clocks use the renderer's monotonic clock.
4. Only a tracked PID with the same creation time qualifies for a window indication. The probe ignores hidden, minimized
   and cloaked windows. It reads no titles, never focuses a window and checks a stable tree at most once per 600 ms.
   For an unchanged observation the renderer receives no new process event. A detected window does not prove a dialog needs input.
5. The graceful stop finishes the current program. Ending the wait requests an early return without killing any process.
   Before dispatch a verified cancellation records `notLaunched`. A blocked UAC request cannot be interrupted this way.
   A helper-owned Store call offers only the graceful stop while the request is in progress.
6. Each run records the wait result, elapsed milliseconds and known reboot evidence. Exit 3010 requests a restart.
   Exit 1641 stops the queue until a later boot. A still-present entry and restart evidence can coexist.
   The number of pending file operations counts only matches in the program's own folder.

## Read-only report

Run `uni batch b-<digits>` or `uni batch b-<digits> --json`. Use the actual batch ID printed by `uni uninstall`.
The command reads both available stores and refuses ambiguous IDs. No command lines, manager output, helper requests,
scans, state changes or automatic continuation are part of this read. Display names and local identifiers remain private data.

Version 1 has `version`, `id`, `createdMs`, `endedMs`, `reason`, `items`, `canContinue` and `continuedBy`.
Rows contain `appId`, `name`, `opId`, `state`, `reason`, `status`, `run` and `canOpen`.
Nullable operation fields are normal. `status` is the journal outcome. `state` describes the queue's current evidence.
For example, a stopped wait can have a recorded `running` status and a later `waitEnded` reason.

| State | Reasons and meaning |
| --- | --- |
| `completed` | `recorded` or `stillInstalled`. The wait ended. Check `status` for failure, partial cleanup or pending review. |
| `running` | `active`, `timedOut` or `waitStopped` with a live writer or observed matching process. |
| `uncertain` | `noResult`, `missingOperation`, `differentOperation`, `invalidRecord`, `helperLost`, `untracked`, `restart` or unresolved wait evidence. |
| `stopped` | `waitEnded` after checking every recorded process, or `restartObserved` after a later boot. Never a claim of successful removal. |
| `skipped` | `stoppedBeforeLaunch`, `gone`, `changed`, `programRunning`, `toolMissing`, `managerRefused`, `helperLost` or `skipped`. |
| `notStarted` | `notStarted`. No operation, run, outcome or skip exists for the row. |

Queue reasons are `finished`, `interrupted`, `user`, `failed`, `helperLost`, `restart`, `restartObserved`, `stillRunning`,
`waitEnded`, `active`, `dismissed`, `continued` and `invalidRecord`. The command's exit code reports readability.
Treat unsupported versions or unknown states as unavailable for action. A skipped entry with an operation ID
requires a readable record with no dispatch or package removal intent. The plain output omits malformed operation IDs.

## Continuation

A stopped wait is rechecked using each recorded PID and creation time. A reused PID is different.
Access denied and absent process evidence do not establish exit. An unresolved helper result also blocks continuation.
A later boot can rule out the old process without proving that the program was removed. Old records lacking an identity
digest require a live name and launch comparison and a new preview. A contradictory receipt is never an approval.

`prepare_remaining` checks the original record and requires exactly its untouched suffix, with no holes or repeated IDs.
The user may reorder that set. On confirmation `continue_from` locks the parent and store, checks the current evidence and
the parent snapshot, then repeats the live preparation. Nothing runs from a command stored in a batch file.

The child records `resumeOf`. The parent records `continuedBy` before dispatch. A crash before publishing the backlink
leaves the child unusable and the parent available. After publication only the child can be continued.
A stale second window cannot consume the parent again. Dismissal preserves existing stop evidence.
The GUI offers continuation only for its own store. A report alone never grants authority to modify another store.

The session mutex ends when its client exits. It cannot keep tracking an orphaned child. Detached services, tasks,
missed descendants and launchers can outlive a process tree. A new review reads the operation and checks its membership
again. Existing scan, ownership, apply and restore guards remain in force.

## Checks

Use `cargo test --locked -p uni-core --test batch --test batch_recovery --test managers --test native --test msix_ops`,
`cargo test --locked -p uni-cli --test flow` and the Tauri unit tests. Include the full workspace before a release.
The dedicated [GUI harness](ui-mocks.md) cases use synthetic data.

`python -B tools/ui-harness/selftest.py batch21sb batchwaitsb batchresumesb batchresumeerrorsb updatechecksb`

On 2026-12-26 all five passed in light, dark, glass and forced colors at 1180×800, 900×620 and 720×496.
The same cases passed at 125%, 150%, 175% and 200% with reduced motion requested.
These are browser checks. Physical display scaling, Narrator and real UAC still need owner verification.

In a seeded Tauri development window the first stand-in waited eight seconds and exited zero without removing its entry.
The GUI and CLI showed the live process, then a failed removal. Stopping after it, restarting the window, preparing,
cancelling and preparing again left exactly two untouched entries. Only opening the first of those results created a scan.
A separate stop during the wait blocked continuation until process exit. Reopening the window then allowed one untouched
program with quiet mode off. Five operation records, one scan and zero cleanup items were observed. The isolated fixture
was cleaned with `uni sandbox-clean`. The CLI helper test used a non-elevated sandbox child.

## Renderer measurements

Run `python -B tools/ui-harness/timing.py --batch` and open the two local URLs in a disposable browser profile.
The second reverses the order of queue sizes. Each series discards five warmups and measures 50 synchronous updates.
The page checks the active row, process text, focus, row count and status badges. Raw series are in `window.timingSamples`.

On Edge 159.0.4402.78 at 1180×800, scale 1, the queue used to recreate the whole list for each event.
It now refreshes the wait details and replaces the previous and current rows only when the index advances.
The pairs below are p50 and p95 in milliseconds, including forced layout. Both use the nearest-rank method
(the 25th and 48th ordered observations of 50).

| Rows | Wait before | Wait after | Advance before | Advance after |
| --- | --- | --- | --- | --- |
| 100 | 1.5 / 2.4 | 0.1 / 0.3 | 1.5 / 2.1 | 0.2 / 0.3 |
| 500 | 4.7 / 6.7 | 0.1 / 0.3 | 4.7 / 7.8 | 0.2 / 0.4 |
| 2,000 | 17.1 / 22.6 | 0.1 / 0.2 | 17.2 / 22.7 | 0.4 / 0.7 |

In reverse order the 2,000-row p50 values were 17.1 → 0.1 and 17.2 → 0.4 ms.
The benchmark excludes painting, IPC, native work, inventory reads and actual uninstall time.
