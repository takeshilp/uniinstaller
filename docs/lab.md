# Windows Sandbox lab

The lab that runs real installers inside Windows Sandbox: the commands, the guard, the host and guest split, snapshots, trace and hidden-entry scenarios.

## When to run the lab
Keep lab runs to a minimum (owner's rule, 2026-11-28). Prove everything that fixtures can prove with `cargo test`, the fixture sandbox
(`UNIINSTALLER_SANDBOX`) and the read-only real-system checks. This rule goes into every plan and agent prompt.
- **Default: no lab.** UI, speed with identical results, report-only features, scoring and parsing covered by fixtures, docs.
- **Affected scenarios only** (`-Scenario <name>`), when a change touches what only real Windows can prove: the move, restore or folder-removal
  primitives, administrator rights, the helper or the protected store, applying or restoring services and tasks, evidence read from real installers
  or real hives, or the lab's own scripts (then the scenarios the edit reaches).
- **Full run:** once before a release, or when the owner asks. During a stage, only when the change goes through every destructive flow (the
  move or restore primitives) and a few scenarios cannot cover it; say why in the report.
- A skipped run is reported as not verified, never as passed.

## Lab (`crates/lab`, `lab/`)
The lab runs real installers and the real `uni_core::ops` flow inside Windows Sandbox. Nothing in `crates/core` changed for it.
- `uni-lab` commands: `check`, `list`, `begin <app>`, `native <op>`, `scan <op>`, `apply <op> default|unblocked [--crash-after-first-move]`,
  `holders <op>`, `close-retry <op>`, `restore <op>`, `purge <op>`, `show <op>`. Exit codes: 2 = refused by the guard, 99 = the deliberate kill of `--crash-after-first-move`, 1 = error.
  `apply` policies: `default` is the product's preselection; `default+reverts` and `default+system` add every unblocked revert or every unblocked service, task and handler shell
  (the groups the product never preselects); `unblocked` ticks every candidate without a hard block and without
  `UserDataLikely`, like a user who ticks everything the product does not warn about.
- Guard: every command except `check` needs `UNIINSTALLER_SANDBOX` (the fixture sandbox, as in the GUI and `uni`) or a Windows Sandbox
  guest: the process token user (`GetUserNameW`, never `%USERNAME%`) is `WDAGUtilityAccount` AND `UNIINSTALLER_LAB` names a local absolute
  folder holding `.uniinstaller-lab`. The first is the proof (the account exists disabled on a normal host), the second is explicit intent.
  Otherwise exit 2 before any `Env` is built. The release build is required in the guest because the debug guard in `ops.rs` still refuses
  `Env::system()` in debug builds. `lab/guest/run.ps1` repeats the token check as its first statement and before `shutdown`.
- Host/guest split: the host (`lab/lab.ps1`) builds into `target\lab\build`, stages `target\lab\out\<run>\_in` (guest scripts, build output,
  marker), launches one sandbox per scenario and waits. The guest sees only `_in` (read-only as `C:\lab`) and its own output folder
  (read-write as `C:\out`); no host-executed script is ever mapped, the analyzer refuses reparse-point inputs and writes results outside
  every mapped folder (`_results`). The guest installs silently, records an independent inventory (`lab/guest/inventory.ps1`: scoped file
  and registry roots, ids in the product's `target_key` form, size+mtime or type+hash fingerprints) before and after every step, drives
  `uni-lab` and shuts down. `lab/analyze.ps1` compares the snapshots with the scenario's golden manifest on the host.
- Manifest classes: `owned` (left behind by the app, the product may remove it), `userdoc` and `control` (must survive), `gap` (known,
  not handled). Verdicts: ERROR, FAIL, RISK, PASS; the rules are in `lab/analyze.ps1` and summarised in `docs/development.md`.
- Snapshots: `s0` baseline, `s1` after installs, `st` (trace scenarios) right after the traced install, `s2` after the native uninstaller, `s3` after the scan,
  `s4a` after a killed apply, `s4` after apply, `s4r` after the rescan, `s5` after restore.
- Tracing in the lab: `uni-lab trace <installer>` runs `trace::installer_launch`, `begin`, `install` (timeout 300 s) and `finish` and prints the journal; it
  fails when the installer did not start, timed out or exited non-zero. A scenario with `"trace": true` has exactly one installer, may set pre-existing state
  with `before_install` (same actions as `after_install`, run before `s0`), the manifest class `revert` (values the install overwrites and the product should
  restore) and the policy `default+reverts` (the preselection plus every unblocked revert). The NSIS test app gets `MODIFY` (points two vendor values at
  itself) and `BACKGROUND` (creates `{PF86}\Other Updater` and changes an unrelated value, a stand-in for a background writer); both are used only by
  `labtrace.exe`. The inventory also covers `LocalLow`.
- Trace rules (`analyze.ps1`, trace scenarios): 15a ERROR when `trace.json` is missing or not linked to the target; 15b FAIL when an owned leftover that
  appeared during the install (`st` minus `s0`, independent of `trace.json`) is not offered; 15c FAIL when a preselected or Safe candidate covers a control,
  userdoc or revert object; 15d each revert value must end `reverted` and equal its pre-install state (ERROR when the install did not change it: a test-app
  bug); 15e FAIL when a control value the install changed is offered as a revert; 15f FAIL when a revert is preselected. Rule 17 (all scenarios) FAILs when a
  removed item covers a place the inventory skips but the product captures (`d3dscache`, `connecteddevicesplatform`). Metrics: `traceCreated`, `traceEvidence`,
  `reverted`.
- Services and tasks: the NSIS test app with `SERVICE` creates the service `LabSvcTool` (`sc create`, demand start, the inert payload as its binary) and the task
  `\Lab Vendor\Lab Service Tool Update` (`schtasks /create /sc onlogon`); the NSIS uninstaller leaves both. The inventory (`inventory.ps1`) records tasks outside `\Microsoft`
  through the Task Scheduler API (`t` lines with the XML hashed, `n` lines for folders; the task files are not listed because re-registering a task rewrites its file) and, besides the
  depth-1 names under `Services`, the full key (values and subkeys) of every third-party service (image under `{PF}`, `{PF86}` or `{PD}`, no `Windows*` or `Microsoft*` folder).
  `analyze.ps1` maps `service:<name>` onto `key:hklm64:system\currentcontrolset\services\<name>`, treats `task:<path>` like a path, counts `t` lines as leftovers and has the policy
  `default+system`. Rule 18 (all scenarios): FAIL when a candidate of the group `services` or `handlers` is preselected. Metric `systemRemoved`: removed service and task items.
  `nsis-machine-svc` (policy `default+system`, `owned` includes `service:labsvctool`, `task:\lab vendor\lab service tool update` and `key:hklm64:software\classes\labsvctool.file\shell`,
  `gap`: the emptied task folder and the two Classes keys; the app's open command is a REG_EXPAND_SZ `"%ProgramFiles%\Lab Vendor\...\labsvc.exe" "%1"`, so the lab also exercises the
  system-environment expansion; the inventory lists the full keys `SOFTWARE\Classes\.labsvc` and `...\LabSvcTool.File`, so that a restored shell would show in `s3` against `s5`):
  PASS in runs 20261119-180421 and 20261119-180600 (the full run, 15 scenarios all PASS): 12 leftovers found of 12, 0 false deletions, 5 items removed (the service and the task among them, 80 Safe,
  not preselected), the service's six values (ImagePath as ExpandString) and the task XML hash equal after the restore (`s3` equals `s5` line for line), `force-service` still `refused:service`.
  Run 20261204-140212 (HKLM file-type shells, `nsis-machine-svc`, `force-service`, `nsis-user`, `crash-resume`, all PASS; baseline: the full run 20261127-021852, 17 PASS): `nsis-machine-svc` now finds 13
  leftovers of 13 (was 12: the new candidate `key:hklm64:software\classes\labsvctool.file\shell`, group `handlers`, Safe 80, no block, not selected), removes 6 (was 5; the shell among them, through the
  helper), `systemRemoved` 2, 0 false deletions, restore ok, `s3` equals `s5` line for line, 4 known gaps (was 3: the `.labsvc` key's default value now shows in the inventory and is listed with the key).
  Rules 8, 10, 11, 18, 20 and 21 PASS. `force-service` still `refused:service`; `nsis-user` 8 of 8 found and removed, restore ok, no item restored as "was not removed" in any of the four;
  `crash-resume` 17 of 17 found, 15 removed, restore ok, resume ok. The stop of a running service is not exercised (the payload is not a service binary).
- Locked file and close-retry (`nsis-user`, scenario key `close`): `lab/build.ps1` compiles `lab/apps/lockholder.cs` with Windows PowerShell 5.1 `Add-Type` into `lockholder.exe`; the guest starts one copy that
  holds `app.log` with no sharing and a second copy that holds nothing (the bystander), then `uni-lab apply`, `holders <op>` and `close-retry <op>` (the lab acts as a user who confirmed the list `holders` showed) and writes
  `locker.json` (the holder's and the bystander's pid and `HasExited`). Rule 19 (close scenarios): FAIL when `op-holders.json` does not name the holder for the locked item, when `closed` has a pid other than the
  holder's or the bystander's pid, when the holder is still running, when the bystander exited, or when an item that holds the locked file is not `removed`; rules 6 to 11 read the operation `close-retry` returned. Metric `closed`.
  PASS in the run 20261119-233620 (`nsis-user` alone) and in the full run 20261119-233732 (15 scenarios PASS, every other row equal to run 20261119-180600): `holders` named `lockholder.exe` (type `mainWindow`, reasons 0), `closed: 1`, the holder exited, the bystander alive, 8 of 8 removed, restore ok, `shutdownError` and
  `restartError` null; the gap `locked file left in place` no longer shows. Not exercised: Explorer, services, elevated holders, an app that refuses to close and a real restart (the console refusal is in `tests/locked.rs`).
- Registry traces of an Electron-style app (`registry-trail`, NSIS define `TRAIL`, added 2026-12-07 for the owner's check of 0.4.1): a per-user app
  with its own URL protocol `HKCU\Software\Classes\labtrail` (`URL:labtrail`, `URL Protocol`, `DefaultIcon`, `shell\open\command`), a taken-over
  `HKCU\Software\Classes\ssh`, a file type (`.labtrail` -> `LabTrail.File`), MuiCache values (`<exe>.FriendlyAppName`, `.ApplicationCompany`), a
  `Compatibility Assistant\Store` value, Electron's `%APPDATA%\Lab Trail` and install-folder files its uninstaller misses (`resources`, `locales`): the
  shapes Termius and Antigravity left on the owner's machine (docs/next-plan.md "Registry recall gaps"). The inventory lists the full keys of those four
  Classes entries and, from the two usage-trace keys, only the values naming `\lab trail\` (`Add-LabValues`: the keys hold every program Windows ran).
  Policy `unblocked`; `gap`: the protocol, extension and file-type keys and both usage-trace keys. Run 20261207-164338 (0.4.1 code): PASS, 12 leftovers
  found of 12, 0 false deletions, 11 items removed, restore `ok`. Preselected only the desktop shortcut, Run and App Paths; the three `shell` keys are
  `handlers` Safe 80, the vendor key `data` Safe 95, `%APPDATA%\Lab Trail` Weak 20, the install-folder leftovers Review 45, none of them preselected.
  Left behind (16 gap lines): both protocol keys with `URL Protocol` and their defaults, `labtrail\DefaultIcon`, `.labtrail`, `LabTrail.File` with its
  `DefaultIcon`, both MuiCache values and the Compatibility Assistant value. As the "Registry recall gaps" items land, these move from `gap` to `owned`.
  Prepared (not run yet): the code of the `claude/registry-recall` branch should remove those too. `gap` is empty; `owned` names the whole protocol, extension and
  file-type keys and the exact MuiCache and Compatibility Assistant values; `control` holds a MuiCache value of `C:\LabControl\control.exe` and a bare protocol key
  `labcontrolproto` (both written by the installer, `Add-LabValues` lists `\labcontrol\` values too). Expected: PASS, nothing left behind, controls intact.
- Firewall rules (`nsis-machine-svc`, docs/firewall.md; prepared 2026-12-09): the `SERVICE` installer adds two rules of the Query User shape with fixed ids (`New-NetFirewallRule`), one `netsh` rule `Lab Svc Tool` (random id) and a control rule with the same display name for `C:\LabControl\control.exe`. `uni-lab` enables the WMI path in the guest only (`firewall::allow_in_guest`). Inventory ids `firewall:<id>` (`Add-LabRules`), pure-GUID ids fold to `firewall:{random-guid}` in `analyze.ps1`, which also reports "rule ids changed: N". Expected: the three rules removed and restored with the same ids and equal bodies, the control rule untouched; if only this part fails, `ENABLED` stays false. Runs 2026-12-09: 20261209-012001 FAIL (the three rules removed, the control untouched, but the restore through the helper reported "not enabled yet": `helper-serve` skipped `lab_env` and its `allow_in_guest`, docs/bugs-lab.md); after the fix 20261209-012122 PASS: 17 leftovers found of 17, 10 removed, the three rules `restored` with their ids and bodies (no "rule ids changed"), restore exact.
- Store probe (`nsis-machine-svc`, scenario key `storeProbe`, rule 20, docs/elevation.md): the guest's elevated flow runs on the real protected store (`lab_env()` opens it; `$q` in `run.ps1` is under
  `%ProgramData%\uniinstaller\<SID>`; `inventory.ps1` skips `{PD}\uniinstaller` and rule 17 forbids an item covering it). After `s4`, `uni-lab store-probe <op> $out` builds a standard user's token in-process (`CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, Administrators deny-only, integrity
  8192, impersonation token; `runas /trustlevel:0x20000` is not used because it keeps the guest's elevated flag and High integrity, docs/bugs-lab.md) and probes on a thread under it, then writes `store-probe.json`
  (the token's own `elevated`, `adminEnabled`, `integrity`). Rule 20: ERROR when the json is missing, has `error`, `elevated` or `adminEnabled` is true, or `integrity` is missing or at least 12288 (a probe that
  was not a medium, non-administrator client proves nothing); FAIL when `rootWritable`, `userDirWritable`, `manifestWritable` or `manifestDacWritable` is true or `manifestReadable`
  is false; `integrity` and `manifestOwner` are written into the result markdown. Runs 2026-11-25: with `runas` (20261125-053514) `nsis-machine-svc` was ERROR (elevated, High integrity); with the in-process token PASS in 20261125-061335 (`elevated` false,
  `integrity` 8192, `adminEnabled` false, every write refused, manifest readable) and in the full run 20261125-061421 (15 PASS, the table of 20261119-233732). Not proven: UAC and real standard-user accounts; details in docs/elevation.md.
- Helper restore (`nsis-machine-svc`, scenario key `helper`, rule 21, docs/elevation.md): after `s4r` the guest runs `uni-lab helper-serve` as its elevated administrator (`helper::run_main`, real mode) and `uni-lab helper-client` as a
  medium-integrity, non-administrator client of the same user (the `lowtoken` impersonation of the store probe), which sends `Restore{op}` through the pipe and writes `op-restore.json` and `helper-client.json`. Rule 21: ERROR when the client
  json is missing or the client was elevated, had `adminEnabled` or had integrity 12288 or more; FAIL on a client or helper error (`helper-serve` exit code) or a missing `op-restore.json`; the restore itself is judged by rules 6 to 11.
  Runs 20261125-065814 and 20261125-155250 (2026-11-25): PASS; the client (integrity 8192, elevated false, adminEnabled false) connected and the restore through the helper was exact. Not proven: UAC, real standard-user accounts, the real `runas` start.
  The `crash-resume` resume cell ("after the move, before the journal update" or "between items") depends on when the kill lands, not on the product: the full run 20261125-155250 showed "between items", two reruns of the scenario (20261125-160757, 20261125-160840) the first text; every one is PASS with the resume ok.
- Restore of chosen items (`nsis-machine-svc`, scenario key `restoreItems: ["service", "task"]`, rule 25, docs/restore.md): before `Restore{op}`, `uni-lab helper-client` sends `RestoreItems` for the items of those target types, bound to the records of `op-rescan.json`, and writes the answer as `op-restore-items.json`. Rule 25: ERROR when that file is missing or no item of those types has a backup; FAIL when a chosen item is not `restored`, any other item with a backup already has a restore outcome, or the status is not `partiallyRestored` with the mixed detail. Checked offline against a copy of an older run (a good file passes; a conflict, an item restored by mistake, a wrong status and a missing file give FAIL, FAIL, FAIL and ERROR). Run 20261204-205835 (2026-12-04): PASS, 13 leftovers of 13, 6 removed, the task and the service `restored` by the first call and the other four items untouched (status `partiallyRestored`, "some items were restored; the others are still removed"), then the restore of the rest `restored`, `s5` equal to `s3`; the client was a medium, non-administrator one (integrity 8192) as in rule 21.
- Other users (`other-users`, scenario key `otherUsers`, rule 22, docs/profiles.md): `labmachine.exe` is a plain per-machine app (publisher "Lab Vendor", `Lab Machine`). After the install
  `run.ps1` starts `seclogon`, creates two local accounts with `net user` (random passwords, they exist only in this guest) and starts `lab/guest/other-user.ps1` under each with `Start-Process -Credential -LoadUserProfile`:
  bob writes `%APPDATA%\Lab Vendor\Lab Machine\settings.ini`, `HKCU\Software\Lab Vendor\Lab Machine\InstallDir` and a Run value `LabMachineUser`, then stays signed in (his process keeps his hive loaded under HKEY_USERS);
  carol writes the settings file only and her process ends, so her hive unloads (`run.ps1` waits up to 60 s for `HKEY_USERS\<SID>` to disappear, probing with a handle it closes at once). The tokens `BOBSID`, `BOBPROFILE`, `CAROLSID`, `CAROLPROFILE` are
  written to `other-users.json` together with `bobAliveAtScan` and `carolLoadedAtScan` (taken just before the scan); `Save-OtherUsers` writes `other-s1.json`, `other-s4.json` and `other-s5.json` (files, sizes and mtimes under each `Roaming\Lab Vendor`, bob's key and Run value).
  Rule 22: ERROR when `other-users.json` or an `other-s*.json` is missing, bob was not alive at the scan or carol's hive was still loaded; FAIL when the three snapshots differ, when `plan.otherUsers` of the scan is not exactly the `expectOther` profiles
  (SID, folder, access states, finding ids) or when any candidate of the scan or the rescan lies in either profile or starts with `key:hku` or `value:hku`. The scenario's `owned`, `select` (`unblocked`) and rules 1 to 11 are the machine-wide ones of `nsis-machine-svc`.
  Runs 2026-11-25: the scenario alone PASS in 20261125-224854 (two local accounts created with `net user` and started through `Start-Process -Credential` worked in the guest; 2 profiles, 4 findings, files and keys equal at s1, s4 and s5), and the full run 20261125-224954: 16 PASS, every other row equal to 20261125-155250. First attempts: `net user` stops to ask for a confirmation when the password is longer than 14 characters (exit -1, the guest error of the first run), so the random password is 14 characters; and a folder's modification time differs between two reads with no change in between (NTFS updates it lazily; the second run flagged it), so `Save-OtherUsers` lists a folder by name and compares only files (size and mtime) and bob's key and Run value.
- Hidden entries: the NSIS test app has a `HIDDEN` flag (`SystemComponent=1`); `labhidden.exe` is the scenario `hidden-user`, `labpluginhidden.exe` the nested
  plugin of `shared-suite-hidden`. `uni-lab list` includes hidden entries and `uni-lab begin` passes `hidden_ok = true` (the lab acts as a user who ticked
  the confirmation; the refusal is tested in `tests/ops.rs`).
- MSI manifest (`msi-keep`, scenario key `msi`, rule 23, metric `msiEvidence`, docs/msi.md): `labmsi.wxs` takes `Shared=1` (a ProgramData component
  `Lab Shared Data\shared.dat` with a fixed component GUID, so two products share it) and `Keep=1` (needs `Shared=1`: a normal component
  `Lab Keep Data\keep.dat` and a permanent one `Lab Permanent Data\perm.dat`); `labmsi-keep.msi` and `labmsi-twin.msi` are built from it, and
  the other two MSIs pass `Keep=0`, `Shared=0`. `msi-keep` installs both and removes `Lab Msi Keep`; the runtime file `Lab Keep Data\cache.bin`
  keeps its folder, which only the manifest finds. Its `owned` list names the program's own key `lab vendor\lab msi keep`, which would otherwise
  fall under the `control` pattern of the shared vendor key. Rule 23 (`"msi": true`: `msi-keep`, `msi-located`, `msi-bare-x86`): ERROR when
  `op-begin.json` has no Windows Installer manifest. Metric `msiEvidence`: unblocked offers with Windows Installer evidence. The gap
  `MSI with empty InstallLocation` is listed only when `msiEvidence` is 0.
  Runs 2026-11-27: 20261127-020624 (`msi-keep`, `msi-bare-x86`, `msi-located`, `force-msi-bare`) and the full run 20261127-021852: 17 PASS.
  `msi-keep`: `Lab Keep Data` offered at Weak 35, ticked by `unblocked` and removed, `Lab Permanent Data` and `Lab Shared Data` Blocked and intact,
  2 leftovers found of 2, 0 false deletions, restore ok, `msiEvidence` 1. `msi-bare-x86`: `Lab Msi Bare` under Program Files (x86) now offered at
  Review 50 and removed (4 found of 5, before 3; the gap is gone; the missed one is the tray Run value). Every other row and every Candidates and
  Applied items table equals the full run 20261126-205830, apart from the added `msiEvidence` line.
- Purge (`force-portable`, scenario key `purge`, rule 24, docs/backups.md): after the restore (`s5`), `run.ps1` begins a second forced operation of the same path (after a restore `force::check` accepts it again: a
  per-user drop has no uninstaller and no Uninstall entry), scans, applies (`q2-list.txt`: the payloads moved into the protected store, `s6`), runs `uni-lab purge <op>` (the `ops::purge` the helper dispatches, on the guest's
  real protected store; the pipe itself is covered by `tests/helper.rs`) and writes `purge.json` (`qExists`) and `s7`. Rule 24: ERROR when `purge.json`, `q2-list.txt`, `s6` or `s7` is missing or the second apply moved
  nothing; FAIL when the purge exits non-zero (its stderr is quoted), `q` is still there, `op-purge.json` has no `backupDeleted` or still lists a `quarantine` or `regBackup`, or `s6` and `s7` differ (the purge changed
  something outside the protected store). Metric `purge`. Run 2026-12-03: 20261203-215548 (`force-portable` only): PASS, 7 leftovers found, 0 false deletions, restore ok, purge: 4 payloads, q removed, outside unchanged.
- Lab shortcuts: see the list below (the ones marked "lab").

- Store and MSIX package (`msix-user`, scenario key `msix`, rule 26, docs/store-apps.md): `lab/build.ps1` builds two tiny signed MSIX packages (`lab/apps/labstore/AppxManifest.xml`, `lab/apps/labstore.cs`, `makeappx` and `signtool` from the Windows SDK): the app `UniinstallerLab.StoreApp` ("Lab Store App") and a control twin `UniinstallerLab.StoreTwin`. The certificate is made in memory per build (subject `CN=Uniinstaller Lab`, code signing), the key and its password stay in `target\lab\tools\sign`, only the `.cer` goes into the build folder. The guest imports the `.cer` into `LocalMachine\TrustedPeople` and runs `Add-AppxPackage` (sideloading works in Windows Sandbox, no Store needed). `after_install` writes `LocalState\notes.txt`, a settings folder and a vendor key, and `run.ps1` makes a desktop `.lnk` to `shell:AppsFolder\<family>!App`. All package steps go through the helper (`helper-client` kinds `remove-package`, `reconcile`, `restore-data`, `reinstall-data`, each in its own session and result folder `h-*`): (1) the app runs: `remove-package` refuses `PKG_RUNNING`; (2) `remove-package --crash-after-keep` exits 99 right after the data is kept (hook `RunOptions.after_keep`, no race), `reconcile` rolls the data back; (3) a new operation: the removal with `pkg-sample.log` sampling the status; scan, apply `unblocked`, rescan, restore (the data item waits); (4) `restore-data` refuses `PKG_DATA_WAITS`; (5) `Add-AppxPackage` again with a fresh `fresh.txt`, `restore-data` swaps (`PKG_SWAPPED`), the note is read back; (6) a third operation, removed, `Add-AppxPackage -Stage`, `pkg-state <family> <op>` says staged, `reinstall-data` registers it and brings the data back. Rule 26 (a to h in the header comment of `analyze.ps1`); rule 11 ignores the kept data folder and `<ProgramData>\Packages\<family>` (Windows deletes it with the registration and makes it again at the next one). The inventory lists the data folders of the lab families one by one (`$script:LabFamilies`; `%LOCALAPPDATA%\Packages` itself stays skipped).
  Runs (2026-12-05): 20261205-115002 ERROR (the scenario file had single backslashes: invalid JSON), 20261205-115046 FAIL only in rule 11 (the `<ProgramData>\Packages\<family>` folder Windows makes at each registration; analyzer calibration, nothing in the product), 20261205-115210 PASS together with `nsis-machine-svc` PASS (13 of 13 leftovers, 6 removed, restore exact; the regression run for the restore, purge and retention code of the package work). `msix-user` in 20261205-115210: 3 leftovers found of 3 (shortcut Review 65, settings folder Weak 20, vendor key Weak 30, none preselected), 4 items removed, restore `ok`, the helper client was a medium, non-administrator one (integrity 8192).
  Facts measured there: the D5 gate holds (Windows removes the package with its data folder moved away, the package is gone, 0.43 s for this tiny package); `Status` reads `Ok`, then `DeploymentInProgress, Servicing` for 2 of 13 samples (200 ms apart) during the removal, then the package is absent (rule 26g, see docs/store-apps.md for the decision); a staged package (`Add-AppxPackage -Stage`) is found by `AppxManifest.xml` in its install folder and registers again with `reinstall`; the whole path with a Store-signed package is not exercised (no Store in the sandbox), only a sideloaded one. Not exercised: a bundle, a package with dependencies, other users, a packaged app that keeps data outside `Packages\<family>`.
