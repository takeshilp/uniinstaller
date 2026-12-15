# Quiet uninstall (roadmap 3e, "Без окон деинсталлятора")

An opt-in mode: the program's uninstaller runs without windows, so a queue of programs can run unattended. Per uninstall (the confirmation dialog) and per
batch (one box on the batch confirmation). Not remembered between uninstalls (owner Q2). Code: `crates/core/src/quiet.rs` (detection, pure parts unit-tested),
`crates/core/src/ops/quiet_run.rs` (the run and its checks), `native.rs` (`run_command`, `wait_tree`, the installer-mutex wait), `batch.rs`, `src-tauri/src/main.rs`,
`ui/app.js`. Tests: `crates/core/tests/quiet.rs`, `tests/batch.rs`, `tests/native.rs`, `tests/helper.rs`, UI harness `quietuac` and `quietslowsb`, lab `quiet-nsis`
and `batch-quiet`.

## Model (additive, no `SCHEMA` bump)
- `Launch.kind: Option<InstallerKind>` (`msi`, `nsis`, `inno`, `burn`, `installShield`; a later build's name reads as `Unknown`) and
  `Launch.quiet: Option<QuietCmd { from: rule | registered, args, argv }>`. Both are filled by `describe` (`quiet::detect`), never for launcher games or packages.
  No `elevate` field and no `runas`: msiexec asks for UAC itself (owner Q1).
- `Launch::same_run(other, quiet)`: every field except `kind`; `quiet` is compared only for a quiet run. Destructured, so a new field (3i adds `manager`)
  cannot be forgotten. The batch uses it at both comparison points (D6).
- `NativeRun.quiet` (the run used the quiet command, absent when false) and `Batch.quiet` (the queue was confirmed with the box).

## Detection rules (first match wins)
1. MSI (`launch.msi_product`): `msiexec.exe /X{GUID} /qb-! /norestart MSIRESTARTMANAGERCONTROL=Disable`. The run rebuilds the command from `system_dir\msiexec.exe`
   and the GUID that `find_guid` returns whole; it must equal the stored args, else `QUIET_CHANGED`.
2. InstallShield (path contains `\InstallShield Installation Information\`): detected, never quiet (needs a response file).
3. Inno (`unins\d{3}.exe` and the `.dat` header "Inno Setup Uninstall Log (" or the live value `Inno Setup: Setup Version`): `<tail> /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`
   (the registered `/SILENT` still shows a progress window and message boxes: 9 of 9 measured).
4. Burn (live `BundleCachePath` equals the exe and `BundleProviderKey` or `BundleUpgradeCode`): `<tail> /quiet /norestart` (the registered string has no `/norestart`: 31 of 31).
5. NSIS (PE overlay `u32 flags, 0xDEADBEEF, "NullsoftInst"`, `flags & 1`, 512-aligned, within 64 KB after the last section): the vendor's quiet string when it passes
   rule Q, else `/S <tail>` (no `_?=`: the uninstaller then removes itself and its folder).
6. No type but a registered quiet string that passes rule Q: that string.
7. Otherwise nothing: the program shows its own window ("покажет своё окно"). Unknown types are never guessed.

Rule Q: a `QuietUninstallString` is accepted only when it starts the same exe as `UninstallString`, is not msiexec, and has parameters different from the normal ones
(0 of 48 measured names another exe).

File reads (PE headers, the `.dat` header) are bounded: `open_plain` opens with `FILE_FLAG_OPEN_REPARSE_POINT`, share 7, refuses reparse points, offline and
recall-on-access files and anything but a regular file; the read runs on a worker thread with a 2 s timeout. Arbitrary bytes never panic (unit test).

## Running (`ops::run_quiet`)
`quiet_command` re-derives the command from the operation's stored `launch` and refuses on any difference: `QUIET_CHANGED` (an edited manifest, a changed
registry entry). Then `quiet_running(env, app, launch)`: the processes whose image lies inside the program's folder (`scan::own_folder`, else the uninstaller's folder
unless it is the Windows folder or a `Package Cache`, and the folder must pass `scan::dir_problem`) are found with Toolhelp plus `QueryFullProcessImageNameW`;
if any runs, nothing starts: `QUIET_RUNNING:<names>` (the `PKG_RUNNING` precedent). MSI waits for `Global\_MSIExecute` to be free first
(`native::wait_msi_idle`, 120 s, opens the mutex with SYNCHRONIZE only and never creates it). Then `native::run_command` and `wait_tree` (the process tree wait
of a normal run, extracted without change). No kill; the hard timeout stays 60 minutes (`StillRunning`); the running screen turns to "ещё работает" after
10 minutes (UI only).

`ops::quiet_shown(op, text)`: after `begin` the GUI's shown command text must equal the stored one (the confirmation binding of the single dialog, like the batch's).
The helper route calls `ops::run_launch_op(env, &op, &opts)`, which handles `opts.quiet`; `force_run` still uses `run_launch` (a forced removal has no quiet command).

## Batch
`batch::create(env, entries, quiet)`; per item `opts.quiet = quiet && op.launch.quiet.is_some()` (set in the Tauri `native` closure); the others run with their
window, in the user's order (owner Q3). A quiet item whose program runs is skipped before `begin` (no operation is created) with `QUIET_RUNNING:names`; the same
code from the native step (the program started in between) is also a skip, not a `Failed` stop. The queue still stops on `StillRunning` and `Restart` (1641);
exit 3010 does not stop it and shows once at the end in the summary ("перезагрузите компьютер"). The confirmation lists each item's command, a strip for the
programs that show their window, one for the UAC prompts (per-machine MSI in an unelevated GUI, hidden when `sandbox`), a note that the uninstaller decides what to
do with user data, and a dependency strip when a selected program is a hidden Burn component other programs may need.

## GUI
Single dialog: the command that will run, the box "Без окон деинсталлятора" (off by default, disabled with a reason when the program has no quiet command or runs;
"проверить ещё раз" calls the new `quiet_running(id)` command), the warning that the uninstaller decides about user data and cannot be stopped, the UAC line,
"Тип установщика" on the card with the technical row "без окон: ...". Batch: the box "Удалять без окон деинсталляторов, где это возможно", per-item commands and strips,
the running subtitle, the summary pill "Без окон" (from `record.quiet && item.launch.quiet`) and the reboot strip. MSI exit codes (1602, 1603, 1618, 1625, 3010...)
have texts in the result detail. All strings are in `ui/strings.js` (`kQuietUsed`, `quietBox`, ... `msiCode`; `S.errors.QUIET_CHANGED`).

## Decisions
A. The quiet command lives inside `Launch` (shown exactly as it runs; `Request::Begin` unchanged). B. The detected type's rule wins over the registered quiet string
for MSI, Inno and Burn (measured: `/SILENT`, no `/norestart`); NSIS keeps the vendor string. C. NSIS plain `/S`. D. MSI `/qb-!`, no elevation code of our own
(owner Q1). E. Evidence: bytes and live values, never names alone. F. No kill, no shorter timeout. G. A running program blocks the quiet run (folder check) and MSI never
asks Restart Manager to close anything (`MSIRESTARTMANAGERCONTROL=Disable`).

## Measurements (read only, the owner's machine, 2026-12-11, `real_system_quiet_kinds`, debug build)
305 entries with a command (103 visible); `describe` of all of them 8.2 s, the slowest 123 ms. Kinds, all / visible: Burn 32/18, Inno 9/9, InstallShield 3/3, MSI 212/26,
NSIS 10/9, none 39/38. Quiet commands: Burn by rule 32/18, Inno by rule 9/9, MSI by rule 212/26, NSIS from the registered string 3/3, NSIS by rule 7/6, no type but a
registered string 3/3; 201 hidden entries have a quiet command. Preview dump (`real_system_preview_dump`) was not re-compared: no scan code changed.

## Adaptations against the plan (the plan was written before 3d and 3g)
`Launch` literals also exist in `ops/browser.rs` (3d): `..Default::default()`. 3g (`--open-path`, finder, watchdog) does not overlap. `quiet_running` takes
`(env, app, launch)` (the helper route and the batch have no operation yet); `run_launch_op` is new instead of a new `run_launch` signature; `seed_quiet` is separate from
`seed` (CLI `sandbox-seed` calls both; seed-based counts do not move); the single dialog got the command `quiet_running(id)` instead of begin-then-check. Cut:
visible-window hint (the `PendingFileRenameOperations` diff came later, docs/locked.md "A restart scheduled by the uninstaller"), the History "без окон" pill (`OpSummary` has no `native`; the batch summary pill stays).

## Lab (`docs/lab-scenarios.md`)
`quiet-nsis` (Lab Quiet, NSIS with `UIUNINST`: a question and a window unless `/S`; `uni-lab native <op> --quiet`) and `batch-quiet` (Lab Quiet, Lab Inno built by ISCC, Lab Ask
of no known type with a Yes/No box answered by the guest clicker, Lab Msi last with a bystander window program holding a file in its folder with sharing; `uni-lab batch --quiet`).
Both PASS on 2026-12-11 (runs 20261211-224912 and 20261211-225632). Known outcome: a file held exclusively (`FileShare.None`) by another program inside an MSI
program's folder fails the quiet run (`Error 1306`, Cancel taken under `/qb-!`, exit 1603, rolled back); the result shows the 1603 text and the program stays installed. Running it
with its window lets the user close the holder and press Retry (docs/bugs-lab-scenarios.md).
The GUI cannot run in the guest, so the confirmation is covered by the harness only. The `/qb-!` UAC prompt is not provable in the guest (elevated token): `docs/manual-checks.md`.

## Shortcuts (each is a `// shortcut:` comment at the named place)
1. `quiet.rs` header: five types only; Chromium `--force-uninstall`, Squirrel without a quiet string, Visual Studio Installer and OneDrive show their window. Upgrade: a measured vendor table.
2. `quiet.rs` `registered`: a quiet string naming another exe is ignored (0 of 48 measured). Upgrade: a vendor table of wrappers.
3. `quiet.rs` header: the NSIS marker is searched in 64 KB after the last section. Upgrade: a walk of the whole overlay.
4. `quiet.rs` `nsis_args`: a `MessageBox` without `/SD` still shows. Upgrade: a visible-window hint. (NSIS and Inno restart needs are not in their exit codes; files they schedule for deletion at the restart are noted from a `PendingFileRenameOperations` diff, docs/locked.md "A restart scheduled by the uninstaller".)
5. `quiet.rs` `MSI_QUIET`: a progress window per product and a UAC prompt per per-machine product. Upgrade: `/qn` from an elevated GUI.
6. InstallShield is never quiet (`quiet.rs` header).
7. `app.js` `QUIET_SLOW_S`: the 10-minute hint is UI only; the box is not remembered.
8. `batch.rs` header: a quiet queue runs only programs that have a quiet command; the others show their window.
9. `native.rs` `images_inside`: a process that cannot be opened, a service host or a shell extension inside `explorer.exe` is not seen.
10. `native.rs` `wait_msi_idle`: after 120 s the run starts anyway (1618 fails that item). Upgrade: retry once.
11. `native.rs` `run_command`: a UAC prompt blocks `ShellExecuteExW`; "Не ждать" and the timeout cannot end it; a prompt answered with another account's credentials runs the uninstaller as that account.
12. `quiet.rs` header: a file read over 2 s counts as no match; the worker thread is left to finish.
