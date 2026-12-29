# Bugs and pitfalls: operations, restore and the store

Uninstall runs, applying removals, locked files, restore and the store. Entry template: symptom, cause, fix, how it was verified.

## A restart request disappeared when the program was still listed (2026-12-20)
- **Symptom.** A run with exit code 3010 and an entry still present was missing from the restart filter.
- **Cause.** The filter inferred the restart request from the main outcome, which already reported the installed entry.
- **Fix.** Read the restart flag and vendor code independently. Keep the next step focused on checking the program.
- **Verified.** `restart_and_native_outcomes_follow_the_operation_not_unrelated_pending_renames` reproduced the missing
  flag. It now covers the combined case, an unrelated rename and a later scan that clears the restart reminder.

## Missing payload and a new file under the old name (2026-12-20)
- **Symptom.** After a restore interruption, a retry could report success for a different file.
- **Cause.** The fallback treated any existing destination as proof that the original was never moved. A newer scan
  could also supply the replacement's identity.
- **Fix.** Save the moved object's ID in its item. A missing payload can settle only on positive evidence.
  A newer plan cannot attest the original. Legacy copies still support the older manifest and its recorded kind.
- **Verified.** `tests/restore/recovery.rs` covers missing and replaced payloads, a new destination, stale scans and
  unchanged bytes during checks. `stage1_manifest_loads_and_restores` exercises a legacy 0.1.1 backup.

## A failed store could look empty or hide the other store (2026-12-20)
- **Symptom.** An invalid operations directory could leave no visible warning. Another read error could suppress the whole list.
- **Cause.** The scan helper classed an invalid directory as absent and the two reads shared a single error return.
- **Fix.** Treat a genuinely absent directory as empty, report failed reads per store and keep the readable rows.
- **Verified.** `an_unreadable_store_and_a_broken_manifest_do_not_hide_readable_history` and `history17sb`.

## A Steam batch test hung the whole launcher test binary (fixed sleep against the process-wide `ops::lock`)
- Symptom: `cargo test --workspace` sometimes never finished: `a_queue_of_steam_games_waits_on_each_library` ran for 25+ minutes and every other `tests/launcher.rs` test reported "running for over 60 seconds"; alone the file passed in 16 s.
- Cause: the test thread removed the first game acf after a fixed 800 ms, assuming the queue had begun it. `ops::lock` is process-wide, so under a full run another launcher test holding it delayed `begin` past 800 ms; the game was gone before `begin`, the queue stopped, and the thread waited forever (unbounded loop) for a second operation that never came.
- Fix: the thread waits for each operation to exist before Steam finishes it, and every wait is bounded (60 s, then the test fails with "the queue never began game N"). Rule: a test thread never waits unbounded, and never times another thread with a fixed sleep where `ops::lock` can delay it.
- Verified: two consecutive full runs, 606 passed each, no test over 60 s.

## GitHub runners are elevated: the Steam wait tests hit the cold-start refusal (ci, release 0.5.0)
- Symptom: ci run 48327304098 on main: five `tests/launcher.rs` wait tests FAILED (`launcher_gone_ms` None, status Failed); all pass on this machine.
- Cause: GitHub `windows-latest` runners run the tests elevated, and with no `steam.exe` process the elevated cold-start refusal (D12, `STEAM_START_FIRST`, docs/launchers.md) fires before the wait. Locally the tests run unelevated, so the refusal never fires.
- Fix: the `steam()` fixture stands up a running `steam.exe` (a copy of cmd.exe that pings for two minutes) once per test binary, only when elevated, which is what the hand-off the tests model needs. The assertions and the refusal are unchanged. Rule: a test whose behaviour depends on elevation must state both cases; CI is elevated, this machine is not.
- Verified: the ci run on the fix commit (see git log of release 0.5.0); locally 574 passed (unelevated path).

## `start /b <file>.bat` leaves a `cmd /K` behind (test fixture)
- Symptom: `tests/native.rs::waits_for_child_after_root_exits` never finished.
- Cause: `cmd /c start "" /b child.bat` runs the batch file through `cmd /K`, which stays open forever.
- Fix: launch `start "" /b cmd /c "<bat>"`.
- Verified: the native test suite passes in about 5 s.

## windows-rs hides `ShellExecuteExW` behind a feature
- Symptom: `unresolved imports SHELLEXECUTEINFOW, ShellExecuteExW`.
- Cause: they need `Win32_System_Registry` as well as `Win32_UI_Shell`.
- Fix: add the feature to `crates/core/Cargo.toml`.

## The msiexec uninstall confirmation is not a plain `IDYES` message box
- Symptom: `msi-*` scenarios ended `native.timedOut` after 300 s; `clicks.log` only said "seen 'Windows Installer' (#32770)".
- Cause: `command::parse_with` rewrites msiexec to `/X{GUID}` without `/quiet`, so Windows Installer shows its own confirmation dialog
  ("Are you sure you want to uninstall this product?"). Its buttons are controls 3001 (Yes) and 3002 (No), there is no control 6, and the
  texts follow the UI language (here Russian).
- Fix: `lab/guest/clicker.ps1` posts `WM_COMMAND` for control 6, or 3001 when 6 is absent, and logs the children of every dialog it does not answer.
- Verified: `msi-located` and `msi-bare-x86` finish; `clicks.log` shows "posted Yes (id 3001)". Note for the product: a real user sees this dialog too,
  and the running screen has no way to answer it for them.

## RmGetList fails with error 5 when a folder is registered
- Symptom: a Restart Manager query for a locked folder item, alone or next to a held file, returned error 5 and the whole answer was lost.
- Cause: `RmRegisterResources` accepts a folder but `RmGetList` then fails with ERROR_ACCESS_DENIED (measured on the owner's machine with the current folder and with Discord's `leveldb` folder).
- Fix: folders are never registered. `rm::blockers` probes each file and folder with a DELETE open and `rm::holders` is given the blocking files only; a held folder is reported as "a folder is open" without a name.
- Verified: read-only probe on 2026-11-19; `tests/locked.rs` and the `rm` unit tests register files only.

## Restart Manager takes about 240 ms per file under Program Files
- Symptom: asking about every file of a program folder under `C:\Program Files` took 25 s for 100 files; a file outside Program Files takes 1 to 14 ms.
- Cause: measured, linear, for 7-Zip and Git files, held or not (an unheld file in the profile is fast, a held one costs about 0.5 s).
- Fix: probe first (`CreateFile` with DELETE access is microseconds per file), register only the files that failed with 32 or 33, at most 64 per item.
- Verified: read-only RM calls on the owner's machine, 2026-11-19; `real_system_lock_holders` prints the timings (`UNI_LOCK_PATHS` adds files of your choice).

## A folder move fails with error 5 when any file inside is open, even with every share flag
- Symptom: moving a folder into quarantine ended `AccessDenied`, not `Locked`, although the open handle in it shared read, write and delete.
- Cause: the move of a folder fails with ERROR_ACCESS_DENIED as long as any file below it is open; only the folder's own handle conflicts through share flags.
- Fix: `rm::held` opens entries below a folder item with no sharing (any open handle then fails with 32), and the item itself with full sharing.
- Verified: `rm::tests::open_file_inside_stops_a_folder_move` (a share-all handle, `fs::rename` returns os error 5) and `rm::tests::blockers_probe`.

## Restart Manager closes console programs with Ctrl+C to the whole console
- Symptom: none in the product (found in planning): a PowerShell holder in a console is reported as type 5 (Console).
- Cause: to stop a console program the Restart Manager attaches to its console from inside the calling process and sends a control signal, which every program in that console receives; the RstrtMgr imports and the documented guidelines say the same.
- Fix: console holders are refused (`HolderBlock::Console`, no close button); the test and lab holder is a compiled window program (`lab/apps/lockholder.cs`), which RM reports as a main-window program and closes with a window message.
- Verified: `tests/locked.rs::console_holder_is_refused` (kind Console, the child untouched) and `close_and_retry_closes_only_the_confirmed_holder` (window holder closed in about 0.6 s, a bystander copy and the test harness untouched).

## Restart Manager returns " " as the name of an exe without a version resource
- Symptom: the holder list shows an empty name.
- Cause: `RM_PROCESS_INFO.strAppName` is a single space for such an exe (the compiled lock holder is one).
- Fix: `rm::holders` trims the name and falls back to the image name.
- Verified: `tests/locked.rs` asserts a non-blank name for the holder; the GUI shows `lockholder.exe`.

## Restore reported Failed for items that were never removed
- Symptom: "Восстановить всё" on an operation whose HKLM items ended `AccessDenied` (no administrator rights) showed `Failed` for each of them, although nothing had been deleted; a Run value whose
  key had been removed in the meantime was written back by creating the key.
- Cause: `restore_registry` merged the backup into the key first and reported the write error; `registry::restore_value` created the key with its parents.
- Fix: compare first (`ops::restore_registry`): an equal key or value is `Restored` with the detail "was not removed" and no write; a partial key is merged and compared; `registry::restore_value`
  returns `ValueRestore` (`Written`, `Equal`, `Differs`, `KeyGone`) and a missing key is a `Conflict`, never recreated.
- Verified: 2026-12-04, `tests/ops.rs`: a deny-write ACL on a key (the old code ends `Failed` with os error 5 when the early return is switched off: negative control), a partial key, a Run value,
  a Run value whose key is gone; lab run 20261204-140212 (`nsis-machine-svc`, `nsis-user`, `crash-resume`): every restore ok, no item restored as "was not removed".

## `NtSetInformationFile(FileRenameInformation)` refuses a one-character name with error 24
- Symptom: the first measurement of the handle-relative rename failed with os error 24 (`ERROR_BAD_LENGTH`); names of two or more characters worked.
- Cause: the buffer length was `offset_of(FileName) + 2 * name length` (22 bytes for one character), and the call refuses a length below `sizeof(FILE_RENAME_INFORMATION)` (24 on x64).
- Fix: `paths::rename_into` passes at least `size_of::<FILE_RENAME_INFO>()`.
- Verified: 2026-11-26, one source file renamed under names of 1, 2, 3, 4 and 13 characters with the short length: only the first failed. `rename_into_stays_in_the_opened_folder` and `move_never_overwrites_and_restore_merges` use one-character names.

## A folder deleted with `FileDispositionInfo` stays listed while another program holds it, so its parent cannot be removed
- Symptom: found before release, by comparing the new handle-based removal with `fs::remove_dir`: with a second handle open with delete sharing (as Explorer, an indexer or an antivirus opens folders, or an open `read_dir`) the call succeeded, the name stayed, and the parent was "not empty".
- Cause: `SetFileInformationByHandle(FileDispositionInfo)` only marks the folder for deletion until the last handle closes; `RemoveDirectoryW` on this build removes the name at once (POSIX semantics).
- Fix: `paths::delete_on_close` uses `FileDispositionInfoEx` with `FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS` and falls back to `FileDispositionInfo` where that is refused. The fallback is not exercised by a test.
- Verified: 2026-11-26, seven cases (plain, read-only, hidden and system, handle with share 7, open `read_dir`, handle with share 3, current folder of a process) give the same outcome as `fs::remove_dir`; `remove_empty_dir_only_removes_itself` holds a listing handle while it removes the folder and its parent.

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
- Fix: `lab/analyze.ps1` ignores `<ProgramData>\Packages\<family>` next to the data folder of the family; Uninstaller itself never offers or touches it.
- Verified: run 20261205-115210 PASS; any other new path still fails rule 11 (the filter names the one folder).

## Restore all sent a data item that must wait
- Symptom: found reading the GUI before it shipped, not in the field: the result screen of a removed package sent every restorable item to `restore`, including the kept data folder while its family was not registered, and the core refuses a bound request that names such an item with `PKG_DATA_WAITS` (all or nothing), so "Восстановить всё" would have failed for the whole operation.
- Cause: the screen counted restorable items from the manifest alone; whether an item can come back now depends on the live registration.
- Fix: `app.js` `pkgWaits` and `restorableNow`: the waiting data row has no checkbox and is left out of the ids of "restore all" and of the group tick; the strip offers "Вернуть данные" once `reinstall_options` says the family is registered. Purge still counts it (its backup exists).
- Verified: harness shots `pkgresult` (no checkbox, wait note) and `pkgback` (checkbox, strip button), self-test `pkgresguikeyssb`. The core refusal is covered by `tests/msix_ops.rs` `reinstall`. Not tried against a real Windows registration.


## A startup switch returned `by_us` unset, and a restored stand-in task lost its triggers (2026-12-10)
- Symptom: right after turning an entry off, the returned entry did not carry the journal record that did it (the toggle's "Вернуть" had nothing to bind); a task restored through the sandbox stand-in came back without triggers.
- Cause: the entry was re-read before the outcome record was rewritten; the stand-in task kept only its path.
- Fix: `startup::set` re-reads the entry after the rewrite; the stand-in task stores its triggers, logon type, user and last run in an Xml marker that `recreate_task` restores.
- Verified: `crates/core/tests/startup.rs` `task_round_trip` and the journal tests.

## An elevated window program was offered for closing in the elevated helper (roadmap 9, found 2026-12-12)
- Symptom: `rm.rs` and `docs/shortcuts.md` said elevated holders are refused, but the elevated helper offered an elevated main-window program for "close and retry" (a graceful `RmShutdown`, which the helper's rights make possible). Cause: `rm::block` had no elevated check; it relied on the Restart Manager reason `RmRebootReasonPermissionDenied`, which only fires for a caller without rights. Fix: `rm::block` takes `elevated` (read from the holder's token in `holders_of`; an unreadable token counts as elevated) and returns `NeedsForce`; the specific reasons (ours, the uninstaller, critical, service, Explorer, console) keep priority. Verified: table rows in `rm.rs` tests; lab `nsis-user` (the holders now start with a standard user's token, `uni-lab spawn-medium`; `closed: 1`, bystander alive).
- Related: a Restart Manager restart starts the program with the caller's token and policies, so `ops::close_and_retry` no longer restarts in a guarded or elevated process (`restart_allowed`).

## Package managers (3i)
- Symptom: upgrade records in `upgrades\` did not show in History of a fresh store. Cause: `ops::history()` returned early when the `operations` folder was missing. Fix: the early return was removed; the upgrade folder is read on its own. Verified: `crates/core/tests/managers.rs` (upgrade history entry).
- Symptom: tests of two winget upgrades failed with `UPGRADE_BUSY` when run in parallel. Cause: `ops::is_busy` is process-wide, so tests that run an operation overlap. Fix: the manager tests serialize with a static mutex (a `Seeded` guard). Verified: `cargo test -p uni-core --test managers` repeated.
- Symptom: an `exit 0` of `scoop uninstall` with the folder still present would have read as success. Cause: status was taken from the exit code. Fix: status comes from the manager's folders only (`manager::entry_state`). Verified: `exit_zero_with_the_folder_still_there_is_present` in `tests/managers.rs`.

## `uni.exe` in 0.9.0 needed the Visual C++ Redistributable (found 2026-12-13)
Symptom: the `uni.exe` shipped in the 0.9.0 installer and portable zip imports `VCRUNTIME140.dll`, so it does not start on a Windows without the Visual C++ Redistributable (two of the owner's other PCs lack it); `uniinstaller.exe` starts there. Cause: tauri-build links the VC runtime statically into the window (`static_vcruntime`), plain cargo builds of `uni-cli` link it dynamically. Fix: `crates/cli/build.rs` calls `static_vcruntime::metabuild()` (a build dependency already in the tree through tauri-build): the VC runtime is linked in, the UCRT (part of Windows) stays dynamic, as in the window. Verified: the release `uni.exe` no longer names `vcruntime140.dll` (checked in the binary), `uni list` runs, workspace tests pass; released in 0.9.1.

## Release notes of 0.9.0 to 0.10.0 lost their line breaks (found 2026-12-13)
Symptom: the GitHub release text of 0.9.0, 0.9.1 and 0.10.0 was one line (the owner: "a strange description"); 0.8.0 was fine. Cause: the portable zip step of `release.yml` (added in 0.9.0) reads the body with `$body = gh release view ...` in PowerShell, which gives an array of lines, and `"$body..."` joins an array with spaces. Fix: `(gh release view ...) -join "`n"`. The three texts were republished from their `.github/release-notes.md` with the SHA-256 line kept. Verified: the joined body keeps all 25 lines of 0.10.0, the old form gives 1.

## A registry link made every registry write follow it, and `delete_key` of a link deleted the target's whole tree (found 2026-12-16, plan mentions-remove S0)
- Symptom: none in use; found while planning the removal of registry mentions. `registry::open` passes no `REG_OPTION_OPEN_LINK`, so every registry write (value delete, value write, key delete, restore) followed a link. In the user's hive that could lead an elevated helper into another loaded user's hive, past `guard_users`, which looks only at the path's hive.
- Measured (HKCU test key, a link made by the test): `RegDeleteTreeW` (winreg `delete_subkey_all`) on the link itself deleted the target's whole tree; on a tree that holds a link it did the same.
- Fix: `registry::stay_in_hive` checks the handle that is written (its `NtQueryKey` name is in the hive asked for: containment, `_Classes` included; fail closed); `create` opens and checks the deepest existing ancestor first; `restore_into` checks every key it creates; `delete_key` refuses a key that is or holds a link (`holds_link`, every key opened with `REG_OPTION_OPEN_LINK`). The check is not "the name equals the expected one": `HKCU\Software\Classes` is `\REGISTRY\USER\<SID>_Classes`, `CurrentControlSet` is `ControlSet001`, and view 32 of `Classes\CLSID` is under `WOW6432Node` while view 32 of `TypeLib` and `App Paths` is not (13 keys measured on the owner's machine).
- Verified: `registry::tests::containment_table` (own hive, `_Classes`, another SID, a SID that has ours as a prefix, machine, `ControlSet001`), `writes_stay_in_their_hive` and `delete_key_refuses_links` fail with the guard removed and pass with it; `create_checks_its_ancestor_and_leaves_nothing_behind`; read-only `real_system_registry_hives` over every registry place `Env` holds plus both Classes roots in both views: 115 pass, 14 not on the machine, 0 refused. A real link out of the hive needs rights a test does not have (the kernel refuses an HKCU link into HKLM, and another user's hive is not writable), so the wiring is tested through `open_as`, which names the hive the handle must stay in.
- Pitfall for tests: a link key is removed with `NtDeleteKey` on a handle opened with `REG_OPTION_OPEN_LINK` (`RegDeleteKeyExW` leaves it); a test that fails before removing its link leaves a test key that `delete_key` now refuses to remove.

## A lifted parent and its separately reviewed value (2026-12-17)

- The seeded review could remove the selected value, then report that the selected parent key had changed.
- The general ordering processes values before keys. The first removal changed the identity captured for the parent.
- Apply processes values from the integrated walk after keys. A successfully removed parent carries the complete backup.
  The child then settles as already absent.
- `blocked_parent_does_not_hide_an_owned_value_and_a_lift_captures_it_once` failed with `Changed` before the fix.
  It verifies one backup and exact key restoration afterwards.

## Sandbox registry links within the user's hive (2026-12-17)

- The hive guard alone allowed a handle reached through a link in one test fixture to name a key in a different fixture.
  Both names belong to the same user.
- `registry::stay_at` checks the actual write handle against the HKCU test branch. Integrated reviews also require
  an exact physical key address and reject linked trees.
- `linked_sandbox_writes_stay_in_their_own_fixture` creates a link between two test keys, verifies that a read resolves,
  and checks that neither a value delete nor a create can change the second fixture.

## Interrupted list edit followed by an external change (2026-12-17)

- The retry of an interrupted sandbox Environment edit could discard the only backup after a user added an entry.
- Recovery recognized the exact edited value. A third value missed that check. The retry then replaced the old record
  with a refusal that had no backup.
- Keep the original journal when the interrupted record is no longer the one reviewed. Mark it `Changed` and allow
  the normal merge restore.
- `an_interruption_followed_by_a_user_edit_keeps_the_only_backup_on_retry` reproduced the missing backup.
  It checks two retries, the unchanged live user edit and restoration of the removed entry.

## Plain CLI reports missed operations stored with administrator rights (2026-12-17)
- Symptom. `uni mentions <op> --json` returned OS error 3 for a protected-store operation. Plain `history` omitted it.
- Cause. These paths used only the base environment's data directory. Commands with a token already routed by id.
- Fix. Use the same read-only id lookup and merged history as the window. Resolve the other store with `store::reader` so reads never create it.
- Verified. `cargo test -p uni-cli --test read_stores` exercises both stores, JSON and CSV, newest-first order, unchanged manifest bytes and a duplicate id refused by both commands.

## The restore-point timeout test sometimes observed a completed worker (2026-12-17)
- Symptom. `a_hung_point_times_out_and_blocks_a_second_snapshot` sometimes received `Created` instead of `TimedOut` on the second request in a workspace run.
- Cause. With a 200 ms caller timeout, the fake worker ended after 700 ms. The caller also ran `ops::begin` in between. The second request could arrive after the worker had already left its slot. A controlled delay reproduced this at 845 ms, while a request at 242 ms was blocked.
- Fix. The test holds an exclusive file lock in its own fixture. After the usual delay the sandbox worker waits for that lock before leaving. The test releases the lock after checking the second request. The real backend and both response-time assertions are unchanged.
- Verified. With temporary timing instrumentation the second requests at 243 ms, 844 ms and 1,734 ms all returned `TimedOut` within the 150 ms bound. After release the next request created exactly one fake point. With instrumentation removed, all seven tests in `--test restore_point` passed in five consecutive debug runs and a release build. The test uses no real restore point.

## The manual UAC sequence stopped at history (2026-12-29)

- The example passed `--elevate` to `history <op> --out h.json`, which accepts only `--out`. It also tried to use an operation after declining the prompt.
- Separate denial from a successful disposable test. Read the protected history without elevation, check the issued token and request rights again for restore.
- The Sandbox recovery fixture recorded exit 64 and no change for the invalid flag, exit 0 for the normal history read and a successful token-bound restore. Real prompt checks remain with the owner.
