# Restore point before an uninstall (roadmap 3h)

An optional Windows restore point, made before the uninstaller runs, next to our own backup. Opt-in, default off. We never roll a point back, never
delete or cancel one, and never write `SystemRestorePointCreationFrequency`: the point is for the user to use in "System Restore" if the uninstaller
breaks something outside what we back up. Code: `crates/core/src/restore_point.rs`, the helper request in `crates/core/src/helper.rs`, the Tauri
commands in `src-tauri/src/main.rs`, the dialog in `ui/app.js`.

## What happens
Order: confirmation (the box "Создать точку восстановления Windows") -> the point -> on a failure a dialog -> `begin` -> the uninstaller. Nothing is begun
before the point, so Cancel after a failed point leaves no Running operation. The result is kept as a `Pending` record and attached to each operation
right after its `begin` (`Operation.restorePoint`, display only: nothing acts on it, so a tampered user-store manifest can only change what History shows).

## Decisions
- **API.** `SRSetRestorePointW`, loaded by hand from `srclient.dll` (`LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_SYSTEM32`, `GetProcAddress`). The `windows` crate's own
  binding links `sfc.dll`: it is never called, only its types and constants are used (feature `Win32_System_Restore`). WMI `CreateRestorePoint` hides the 24 h skip the
  same way and gives no sequence number, so it is not used; WMI is used for reads only.
- **BEGIN, then END at once**, before the uninstaller starts (`APPLICATION_UNINSTALL`). The snapshot is taken at BEGIN, so it holds the state before the uninstall; an
  immediate END leaves no open point after a crash, a lost helper connection or a 30-minute uninstaller. END uses the sequence BEGIN returned, also on a skip. Never
  `CANCELLED_OPERATION` (the user may need the point even when the uninstaller was cancelled).
- **Outcome, honest** (`PointOutcome`): `created`, `skipped` (Windows keeps one point per interval; the call succeeds and returns the earlier sequence), `off`
  (error 1058, system protection disabled), `unavailable` (the API cannot be loaded), `needsRights`, `failed` (with the Windows code), `timedOut`, and `unknown` (read from a
  later build). `classify`: the highest `SequenceNumber` in `ROOT\default:SystemRestore` before the call against the sequence returned; `seq > max` is a new point. When the
  read before fails: our description plus `CreationTime >= t0 - 120 s`. When both reads fail only the number is shown. The frequency value is never read to decide.
- **Rights.** The call needs administrator rights. Routes, chosen as `uninstall` does: the connected helper (`Request::RestorePoint`), or an elevated GUI on the
  protected store (a local call). Otherwise the box is disabled with "Нужны права администратора" and the usual grant button. Debug builds never reach the real API
  (`real_guard`, inside `real()` and in `create`); the sandbox gets a fake (below).
- **Process-wide COM security in the helper.** SRSetRestorePoint calls back from `NetworkService`, `LocalService` and `SYSTEM`, which Microsoft says must be allowed
  with `CoInitializeSecurity`. `helper::run_main` starts the thread `com-keeper` first, in both modes: `CoInitializeEx(MTA)`, then `CoInitializeSecurity` with an
  absolute SD (the self-relative one is refused) built from `O:BAG:BAD:(A;;0x1;;;LS)(A;;0x1;;;NS)(A;;0x1;;;PS)(A;;0x1;;;SY)(A;;0x1;;;BA)`, `PKT_PRIVACY`, `IDENTIFY`,
  `EOAC_DISABLE_AAA | EOAC_NO_CUSTOM_MARSHAL`. It never calls `CoUninitialize`. The HRESULT is kept (`com_security()`) and written as `comCode` on every point the
  helper makes, so a failed setup shows in the result and in the lab. The main thread's STA (WMI firewall, shell links, task scheduler) is not touched.
  The SD builder `com_sd()` is unit-tested against the sample's SDDL (Windows prints the owner as `CC` for the same mask) and is not self-relative.
- **Bounded wait.** The point is made on its own thread (`com` MTA); the caller waits `recv_timeout(POINT_WAIT)`, 10 minutes. On a timeout: `timedOut`, the thread
  finishes BEGIN and its own END in the background, its late result is dropped. The waiter holds `ops::lock()` (so `is_busy()` covers the local route), never the
  thread. An in-flight flag makes a `create` during that time return `timedOut` at once, with no second snapshot.
- **Checks before the snapshot, and a rate limit.** Every id must pass `ops::describe`, none may be Uniinstaller itself, at least one must be a program that is not a
  Store package. Otherwise an error (shown by the failure dialog) and no snapshot. A process-wide `LAST`: when the last created point of this process is younger than
  10 minutes it is returned again as `skipped` with `reused: true`; no new snapshot. This matters where Windows does not limit (frequency 0, as on the owner's machine).
- **Description** `Uniinstaller: <name>` (`+<n-1>` for a batch), control characters removed, encoded to UTF-16 and cut to at most 255 units, never inside a surrogate pair.
- **One point per batch**, made before the queue and attached to every operation the queue begins. A queue of packages only gets no box; a mixed queue gets one
  with a muted line that the point does not bring Store apps back.
- **Pending record** (`restore_point::Pending`): bound to the program ids, `take` returns the point for a listed id once. It is dropped after 30 minutes since the last
  use (a sliding window: a queue's next `begin` can follow a long uninstaller) and when a `Begin` of an unlisted id arrives. The helper keeps it in its `Session`, the
  GUI in `PointSlot` for the local route.
- **Sandbox fake.** In sandbox mode (the GUI and the sandbox helper) `fake` reads `<sandbox root>\restore-point-mode` (`created`, `skipped`, `off`, `unavailable`,
  `needsRights`, `failed:<code>`, `hang`) and appends the points to `<sandbox root>\restore-points.json`. Never touches Windows.
  The `hang` fixture can keep the worker in flight after its normal delay by holding an exclusive lock on
  `<sandbox root>\restore-point-hold` until the second request returns. The test drops the lock before checking recovery.
- **Not offered:** package-only removals (System Restore does not reinstall a package), forced removal by path.
- **Choice remembered** in `localStorage` key `uni-restore-point` (`'1'`), saved when the user runs an uninstall; default off. It has no safety meaning, so it is not
  in the backups `settings.json`.
- **Failure asks, skip informs.** `created` and `skipped` go on; every other outcome (and a refusal) opens "Точку восстановления создать не удалось" with
  "Удалить без точки" and Cancel (focus on Cancel). While the point is made the screen is `running` with `runPhase: 'point'`, no Back and no stop.
- **Pre-check** (`restore_point_status`, registry only, no rights): policy `DisableSR=1` disables the box; `RPSessionInterval=0` shows a warning (the value is global, only
  a hint). A neutral line about the interval is shown unless `SystemRestorePointCreationFrequency` is 0. A muted cost line is always shown: Windows may delete the
  oldest restore points and the previous versions of files to free space.
- **The updater** (`update_install`) refuses while a point is being created (`PointSlot.creating`, local route; the helper route holds the client).

## Measurements (read-only, 2026-12-09, owner's machine, no rights)
- `SystemRestore` key: `RPSessionInterval=1`, `SystemRestorePointCreationFrequency=0` (Windows never skips here), `cfg\DiskPercent=15`, no policy key.
- WMI `root/default:SystemRestore` is access denied without rights; `SystemRestoreConfig` is readable. Services `VSS` and `swprv` are Manual and stopped: the first point
  is slow.
- Windows documents that the 24 h skip returns TRUE, `ERROR_SUCCESS` and the earlier sequence number.
- No real point was made by this work: debug builds cannot, and there is no test that calls the real backend. The real call is checked by the lab and the owner
  (docs/manual-checks.md).

## Shortcuts
Listed in docs/shortcuts.md ("Restore point"): END right after BEGIN; per-process rate limit; the wait is bounded but creation cannot be cancelled; the elevated GUI
sets no COM security; the off hint is global; the skip detection fallback; forced and package-only removals get no box; an older build drops `restorePoint` when it next
saves the manifest.

## Lab
Scenario `nsis-machine-svc` (key `restorePoint`): after the last snapshot (`s5`) the guest runs `Enable-ComputerRestore -Drive C:\` (logged, not fatal), installs a small extra program (`labmachine.exe`; the scenario's own program is gone and the helper refuses an unknown id) and starts a helper session of its own: `uni-lab helper-client ... --point=<app id>`
sends only `RestorePoint` and writes `helper-point.json`; a failure there is logged and cannot stop the scenario. The step must stay after the last snapshot (docs/bugs-lab-scenarios.md: Windows removes empty locale folders after a point). The restores at `s4r` use another helper session, whose COM security
(`com-keeper`, started with every helper) is shown not to break the firewall and task restores. Analyzer rule 27: any answer passes and is reported; `unknown`, a
created point without a sequence number, or a helper error is FAIL; a `comCode` is RISK. Run 20261209-143318 (2026-12-09): PASS; in the Sandbox guest System Restore works: outcome `created`, sequence number 2, no `comCode`; the `s4r` helper restores (firewall rules, the task) passed with the COM security set.
