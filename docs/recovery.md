# Recovery in 0.17

Development notes for [C-1 through C-4](plan-after-0.15.md#c-make-recovery-predictable), 2026-12-20.
The [restore rules](restore.md), [store boundary](elevation.md) and [retention rules](backups.md) still govern every write.
Neither the check nor the quarantine can undo changes made by a vendor's own uninstaller.

## Find the operation

History searches by program name or operation ID. Combine a state filter with the user or protected store.
The count and estimated file bytes refer to the displayed rows. The list preserves the query, filters and focused operation
on return from its result. F5 reads the stores again. A late reply cannot reopen an older selection.

| Filter | What it means | Next action |
| --- | --- | --- |
| Interrupted | The journal still shows a running operation, unfinished item, restore intent or incomplete purge. Another process may still be working. | Inspect the last recorded step. Check whether the program is still listed, check the interrupted items or finish a purge. There is no automatic native retry. |
| Locked | At least one item ended with `Locked`. | Inspect the current holders when available. Use the existing retry or restart controls only when allowed. |
| Restart requested | A restart marker, a pending native run or a matched pending deletion remains in the journal. | Check the restart notice. A post-reboot scan can clear the pending state while the original vendor code stays visible. |
| Expiring | The effective period has elapsed or ends within seven days. | Check the copy before the next eligible sweep. |
| Partially restored | Some items remain, a restore failed or a permanent removal prevents a full return. | Check the outstanding items and the per-item explanations. |
| Permanent | At least one legacy no-copy deletion completed. | Inspect what was removed. There is no restore, backup or purge action for that item. |
| Unreadable | A manifest is broken, a store failed to enumerate or an ID occurs in both stores. | Inspect the folder when known or refresh after checking access. Never guess a store. |

A genuinely absent operations directory is an empty store. An invalid directory or a read failure is a separate
`HistoryEntry::Unavailable`. A readable store remains usable. A broken manifest carries its store identity.
Search and state filters retain the incomplete-results warning for each selected store even if there are no matches.
If a vendor requests a restart while its program is still listed, both facts remain visible and the first step is to check the program.

## Check before restore

`Проверить возврат` checks all eligible records. With a selection, `Проверить выбранное` checks that selection.
Checking opens a dialog with focus on Cancel. Nothing changes when the dialog is dismissed.
An explicit restore of all, selected, interrupted or separately saved package data goes through the same check.
A clear request without extra dependencies proceeds. A mixed request stops and offers a fresh check of the ready subset.
The existing package reinstallation and automatic rollback during a failed package removal retain their own guarded flows.

`restore_check(op_id, protected, items)` routes to the source store. Each `SeenItem` contains a candidate ID and its `atMs`.
The core reads the stored targets and backup paths. The endpoint accepts no path or proposed write from the page.
It takes no operation lock, creates no folders, settles no intent, starts no helper and saves no manifest.
The result lists rows, required additions (`needs`) and optional executable dependencies (`uses`).

| Finding | Examples |
| --- | --- |
| Ready | A free destination, the same object already in place, a supported merge, a parent to create or a checked parent to include. |
| Conflict | A different file, a changed registry value, a missing required registry key with no backup, a name already in use or a collision inside a directory merge. |
| Unavailable | A missing or replaced payload, blocked location, unavailable helper, wrong store for this token, a package that is not ready or a blocked dependency. |
| Unknown | A read failed, the identity is unprovable or a directory comparison reached its limit. |

Only the user's original ready choices can start a subset restore. An unneeded parent cannot be restored as a side effect of a blocked child.
Mandatory parents and whole Chocolatey groups are expanded before the prompt. A blocked group member prevents a partial group restore.
Service and task executable paths in other open items remain optional. Choosing them triggers another check.
The page verifies the IDs and stamps against its current operation, including additions. A changed selection, navigation, cancellation
or newer operation invalidates a pending answer. The helper protocol is unchanged.

**A check is a snapshot.** Another process can change files, registry data, permissions or the journal at any time.
The check uses the reader's token, even with a connected helper. It checks the store and known privilege requirements.
Only the write can resolve all ACL, sharing and live Windows conditions. Directory comparisons visit up to 4,096 entries
in overlapping real directories per item. They never intentionally descend through a junction.
The real restore still routes again, takes the write lock, validates the requested stamps and dependencies, records intent
and checks live conditions. The existing refusal to overwrite remains in force.

## Identity and outcomes

A new optional `ItemRecord.payloadId` stores the file ID passed to the checked move, including a package data folder.
The intent is durable before the move. Failed moves clear it when no payload remains. Purge clears it and reports omit it.
A different payload kind or a different recorded ID stops a restore. An older writer can drop `payloadId`.
A legacy payload is checked for its kind. If it is absent, only the matching original ID can settle the record.
For older records this evidence may come from the matching plan candidate if its plan predates the item.
A subsequent rescan can describe a new file under the old name and cannot prove that the old file returned.

The GUI, `uni history`, `uni history <op-id>` and exported operation JSON share `ops::recovery::describe`.
The export computes the facts before redacting the settings backups. The derived `recovery` object is ignored on input
and never saved into a journal. The CLI's `--out` token remains bound to the visible records.

Removal outcomes and later restore outcomes are separate. A file moved to quarantine and then returned counts once in each.
[Secondary quarantine](volume-quarantine.md) contributes to the same backup counts and dates.
Check the original disk, vault, item and parent before restoring. An unavailable or changed disk
keeps the record open. Reconnect and request a new check, or select an independent item.

`NotFound` is already absent. `InProgress` records an uncertain removal. A no-copy item counts as permanent only after `Removed`.
The last completed step comes from the journal, without inferring completion from an intent. The summary distinguishes the vendor's
outcome and exit code, file moves, settings, permanent removals, locks, restart requests, failed and skipped items, conflicts,
missing copies and interrupted returns. A historical count of moves does not indicate that a payload still exists.

## Retention and the hold decision

The history row shows the effective policy of the operation's store, estimated file bytes when known and the date after which
the backup is eligible. Registry data is outside the byte estimate. The current reader uses the existing `retentionFromMs`
anchor and the effective setting returned by the core. A disabled rule, missing metadata or paused operation produces no expiry date.
The protected store and user store have different sweep opportunities. An eligible date is an estimate.
See [backups](backups.md) for the actual locked decision and the treatment of incomplete purges.

**No individual hold is active in 0.17.** Both 0.15 and the local 0.16 writer can purge an eligible operation
without consulting an added hold flag. Rewriting the age anchor would also change unrelated retention behavior.
The default policy, settings files and sweep are unchanged.

A future hold would be an explicit, reversible action in the owning store. The confirmation would show the operation ID,
file estimate and either an end date or an indefinite hold. Releasing it must show whether the next sweep can delete the copy.
The writer and sweeper must use the same operation lock, atomically persist and reread the hold, and refuse a hold after purge intent.
Expired, damaged and interrupted changes need deterministic tests. A downgrade must either preserve the hold for every supported
writer or prevent that writer from sweeping the copy. Until then the UI offers dates and warnings only.

## Checks

- `cargo test -p uni-core --locked --test restore --test ops --test backups` covers the journal, legacy manifest,
  conflicts, missing stores, service and task links, registry parents, group dependencies, interrupted return, purge and retention.
- `cargo test -p uni-cli --locked --test read_stores` checks read-only routing and the shared JSON facts.
- `node --test tools/ui-harness/recovery.test.mjs` checks filter intersections, retention boundaries and stale responses.
- `python -B tools/ui-harness/selftest.py history17sb restore17sb late17sb permanent17sb interrupted17sb protected17sb`
  exercises the actual page in Edge with synthetic data. Screenshot names are `history17`, `recovery17`, `check17` and `check17none`.
- The [development sandbox](development.md) can test a real move. Seed Sandbox Notes, select only its desktop shortcut and
  put a new test file at its old path. Verify the check leaves the new file, payload and journal unchanged.
  Move the test file aside inside the sandbox, recheck, explicitly restore the shortcut and compare the history and report.
  Never run this exercise on a real installation.

### Local results, 2026-12-20

- `cargo test --workspace --locked --no-fail-fast` passed 1,294 tests with 55 ignored. After the restart filter fix,
  the affected suites (`ops`, `restore`, `backups`, `msix_ops`, `locked`, `native`, `read_stores`, `no_copy`) passed
  148 tests with one timing test ignored. Workspace Clippy passed for all targets with warnings denied.
- `cargo test --release -p uni-core --locked --test restore restore_cost_of_300_items -- --ignored --nocapture`
  measured one synthetic 300-file check at 177.5 ms and the actual restore at 436.3 ms. The journal was 319,028 bytes.
  These are single local observations.
- All nine Node checks for review and recovery passed. The Edge mock suite passed 998 checks across 69 scenarios.
  The six recovery scenarios also passed at 720 × 496 in dark mode and at 900 × 620 with forced colors and a backdrop
  in separate runs. The contrast script passed 132 checks.
- A hidden Tauri development window and the debug CLI used a fresh `UNIINSTALLER_SANDBOX`. The 29 checks included
  navigating to the exact expiry, simulating a saved restore intent, checking a replacement at the old name, cancelling
  a ready preview, explicitly restoring, comparing bytes and reconciling the GUI, CLI history and exported report.
  The test used the seeded desktop shortcut and no administrator rights. It did not test a real vendor, reboot, UAC
  transition or an independent machine.

### History rendering

On 2026-12-20, headless Edge 159.0.4402.72 on Windows build 26300, Ryzen 7 9800X3D, GPU disabled,
900 × 620. Two fresh browser profiles, ten paired repetitions per size per profile after one warm-up per version.
Alternate which version goes first. Measure `renderHistoryList()` through the list's `offsetHeight` using
`performance.now()` with real time. Include row creation, replacement, layout and keyboard focus bookkeeping.
Exclude startup, store reads, IPC and the final paint.

Each synthetic operation has a timestamp, seven objects, a different file estimate and a 90-day policy. Alternate
completed and partly completed operations and use the protected store for one in eight. Compare the entire list markup
including order, keyboard stop and dates. It matched for both sizes. The only change under test was sharing two
Russian date formatters across a render. A refresh still picks up the current time zone.

| Operations | Old median (ms) | New median (ms) | Old p90 (ms) | New p90 (ms) |
| --- | ---: | ---: | ---: | ---: |
| 100 | 13.65 / 13.0 | 7.7 / 7.7 | 14.5 / 15.3 | 8.9 / 8.4 |
| 1,000 | 140.35 / 145.85 | 84.9 / 84.95 | 164.6 / 173.1 | 98.1 / 102.0 |

The [full history timing](plan-validation.md#performance) still needs ordinary and large journals, cold runs and
a second hardware class. These figures describe a warm page with records already in memory.
