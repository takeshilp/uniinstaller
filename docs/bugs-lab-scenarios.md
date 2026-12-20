# Bugs and pitfalls: single lab scenarios

Findings of single lab scenarios (split from `docs/bugs-lab.md` on 2026-12-16, which was past 31 KB). Entry template: symptom, cause, fix, how it was verified. The Windows Sandbox, PowerShell 5.1 and manifest pitfalls are in `docs/bugs-lab.md`.

## The helper restored firewall rules as "not enabled yet" (lab `nsis-machine-svc`)
- Symptom: run 20261209-012001 removed the three lab firewall rules, then the restore reported each as Failed with "removing firewall rules is not enabled yet"; restore not exact, "rule ids changed: 3".
- Cause: the guest enables the WMI path with `firewall::allow_in_guest()` inside `lab_env()`, but `helper-serve` (the scenario key `helper` restores through it) runs its own guest check and never calls `lab_env`.
- Fix: `crates/lab/src/main.rs` calls `allow_in_guest()` right after the guest check of `store-probe`, `helper-serve` and `helper-client`. The product is unchanged (`ENABLED` false outside the guest).
- Verified: run 20261209-012122 `nsis-machine-svc` PASS, the three rules restored with the same ids and bodies.

## A restore point in the guest makes rule 10 FAIL (empty locale folders removed)
- Symptom: run 20261209-142859 `nsis-machine-svc` FAIL by rule 10 ("the scan changed the system", 6 differences s2 vs s3): removed `path:c:\program files (x86)\common files\microsoft shared\msinfo\ru-ru`, `...\windows media player\en-us`, `...\windows nt\tabletextservice\ru-ru`, `c:\program files\windows defender advanced threat protection\en-us`, `c:\program files\windows media player\en-us`. The scan is read-only and passed in earlier runs.
- Cause: the guest made a real System Restore point (`Enable-ComputerRestore` plus the helper's `RestorePoint`, outcome created) three seconds before the scan; Windows removes empty locale folders under Program Files in the background shortly after a point. Not our code.
- Fix: the whole restore point step (`Enable-ComputerRestore`, an extra program `labmachine.exe` and the helper session that only requests the point) runs after the last snapshot (`s5`) in `lab/guest/run.ps1`, with nothing compared afterwards. Rule 10 and its paths are unchanged. The step needs its own program because the scenario's one is gone by then and the helper refuses an unknown id. Rule: never make a point, or change System Protection, before a snapshot a later rule compares.
- Verified: run 20261209-142859 shows the failure; run 20261209-143318 PASS with the step after s5 (point created, seq 2, no comCode; helper restores of the firewall rules and the task intact).

## An app id with spaces is split on its way to `uni-lab` (steam-handoff, steam-cold)
- Symptom: run 20261209-192635: both Steam scenarios ERROR, `uni-lab begin HKLM64:Steam App 4242 -> 1`, `op-begin.json.err` "program not found: HKLM64:Steam".
- Cause: `Start-Process -ArgumentList` joins the array without quoting in PowerShell 5.1, and Steam ids (`Steam App <id>`) are the first app ids with spaces passed through the `Lab` function.
- Fix: the `Lab` function in `lab/guest/run.ps1` quotes every argument that holds a space and is not quoted yet. In the same run the game acf (removed by the fake Steam, as real Steam does) was missing from `owned` in `steam-handoff.json`, so the analyzer called it a test-app bug; it is listed now.
- Verified: run 20261209-192755 PASS for both (steam-handoff re-analyzed after the `owned` fix, same data).

## Lab rule 30 flagged a shared Policies key and the App Paths mirror (browser-ext, 2026-12-11)
- Symptom: run 20261211-210838 FAILed twice. "apply report does not match reality: vanished unreported value:hklm32:software\policies\google\chrome\extensioninstallforcelist|2", and "an object is offered twice: key:hklm64:...\app paths\labbrowser.exe".
- Cause: not product bugs. `HKLM\SOFTWARE\Policies` is shared between the registry views, so the snapshot's 32-bit read of `SOFTWARE` lists the same key as `hklm32:` (the product reads policy roots in the 64-bit view only, asserted by `policy_roots_exist_in_the_64_bit_view_and_hkcu_only`); removing the value showed up under an id the report did not carry. The App Paths key is mirrored between the views and the product lists both (the old, documented mirror; `Norm-Id` folds them), so the new "offered twice" check of rule 30 fired on it.
- Fix: `Norm-Id` in `lab/analyze.ps1` folds `hklm32:software\policies\` onto the 64 view; the duplicate check of rule 30 looks at the Browser and Policies groups and the host keys only (the rule is not weakened: it still fails on a repeated browser or policy candidate).
- Verified: run 20261211-210838 FAIL on both; the same run re-analyzed with the fixed `Norm-Id` and duplicate check PASS (15 found, 0 missed, 0 false deletions, one expected gap: the Edge forcelist value 1); the product test above passes.

## The menu probe: quirks of the first run (`menu-probe`, 2026-12-11)
- Symptom: run 20261211-211626 passed, but Cyrillic and emoji `%1` could not be read and the json hits looked like PowerShell objects.
- Cause: the probe's command printed `%1` through `cmd`, whose code page garbles non-ASCII output; hits read with `Get-Content` were serialized with note properties; 8.3 short names are off in a fresh sandbox, so the short-folder cell measured the long name.
- Fix: none in the probe (the table and the decision did not depend on them); read `probe-hits.txt` or `.value`, not the object. The Cyrillic and emoji `%1` stay a manual check (docs/manual-checks.md, Explorer menu 4).
- Verified: the same run, files in `target\lab\out\20261211-211626\menu-probe`.

## WebView2 in Windows Sandbox

- Symptom. `own-menu` saw no running browser, `EBWebView` directory or hand-off pipe through WMI or `Start-Process`.
  Starting with run 20261211-220916 this appeared as two known gaps. `portable` checked creation of `portable-data` and always listed the window as a gap.
- Cause verified on 2026-12-20 with the published 0.15.0 build. The guest registered `157.0.4341.46` but had `159.0.4402.55` and `159.0.4402.72` on disk.
  The WebView2 loader returned `0x80070002` for automatic discovery and `0x00000000` with the actual browser directory.
  UI Automation read Tauri's missing-runtime dialog. The app had not reached WebView2 environment creation.
- Fix. After the guest guards, `lab/guest/webview.ps1` checks that the registered machine version is absent. On this image it picks the highest newer
  numeric version under `Program Files (x86)\Microsoft\EdgeWebView\Application`. Both browser and x64 engine must have that product version.
  Run 20261220-032217 caught a first attempt that assumed a single version on disk. Two entries disabled that workaround and both scenarios failed.
  Only the guest launch uses [the browser directory environment variable](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/webview2-idl?view=webview2-1.0.3800.47).
  WMI receives the [child environment](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-processstartup) explicitly.
  Registry values, installed files and production loader settings remain unchanged.
- Verification. Direct selection in the diagnostic guest made both hand-offs pass with the original 0.15.0 installer.
  `powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -Scenario own-menu,portable` tests the window, the calls from the page, both paths and profile isolation.
  `lab/test-window-launch.ps1` covers missing, duplicate, skipped and failed steps and the old report format.
  Run 20261220-032429 passed all 12 `own-menu` checks. Run 20261220-033550 passed all seven `portable` checks without gaps.
  [The Medium token fix](bugs-lab.md#portable-webview2-could-not-create-its-sandboxed-child-processes) was also needed for the portable GUI.

## A quiet MSI run failed with 1603 next to an exclusive lock (`batch-quiet`, 2026-12-11)
- Symptom: runs 20261211-224912 and 20261211-225312 FAIL: `Lab Msi exit code 1603`, the Uninstall entry still there at `s2`; the bystander alive.
- Cause: `lockholder.exe` held `readme.txt` with `FileShare.None`. The Windows Installer log (policy `Logging=voicewarmupx`, copied out by `lab/guest/batch.ps1`)
  shows `Error 1306. Another application has exclusive access to the file`: the file cannot even be moved aside, and under `/qb-!` the Retry/Cancel box takes
  Cancel, so the removal rolls back with 1603. Real behaviour, not a product bug: the run reports `failed`, "program still installed", and the 1603 text.
- Fix: `lockholder.exe` takes an optional fourth argument `share` (read, write and delete sharing, the way an ordinary reader holds a file); `batch-quiet` uses it.
  The `close` scenario keeps the exclusive hold. A quiet MSI removal next to an exclusively held file is a known outcome (docs/quiet.md).
- Verified: run 20261211-225632 PASS (Lab Msi exit 0, the bystander alive).

## Tests that spawn cmd with quoted arguments (3i)
- Symptom: a `native` test that passed an inline quoted command line through `Command::args` hung for minutes. Cause: `cmd /c` saw mangled quotes and waited on an interactive prompt. Fix: the test writes a `.bat` file and runs that. Verified: `crates/core/tests/native.rs` `a_descendant_that_prints_late_is_waited_for`.

## `Expand-Archive` does not load in the guest (`managers-probe`, 2026-12-12)
- Symptom: run 20261212-014503 FAIL: "The 'Expand-Archive' (then 'Compress-Archive') command was found in the module 'Microsoft.PowerShell.Archive', but the module could not be loaded".
- Cause: the Windows PowerShell 5.1 archive module fails to load in the Windows Sandbox guest session the lab runs in.
- Fix: `lab/guest/managers.ps1` unzips and zips with `[IO.Compression.ZipFile]` (`ExtractToDirectory`, `CreateFromDirectory`); no module, and a `.nupkg` needs no `.zip` copy.
- Verified: run 20261212-014728 `managers-probe` PASS.

## Chocolatey reported success and removed nothing (`choco-batch`, 2026-12-12)
- Symptom: run 20261212-014919 FAIL: "Lab Machine: the Uninstall entry is still there at s2"; `choco uninstall` exit 0, "successfully uninstalled".
- Cause: the test package `labchoco.install` had no `chocolateyUninstall.ps1`. Free Chocolatey's auto uninstaller could not detect the NSIS type, asked
  "Uninstall may not be silent (could not detect). Proceed?", took the default No under `-y`, removed nothing and still reported success. Real behaviour: the
  product verified the entry, reported `failed`, "program still installed", and showed the tool output. Community packages for exe installers ship an uninstall script.
- Fix: the package gets the usual script (`Get-UninstallRegistryKey` + `Uninstall-ChocolateyPackage ... /S`). Also `scoop-app` classifies Scoop's cache file
  of the app (`{SCOOP}\cache\labscoop#1.0.0#ce1c454.zip`, offered unchecked as the scenario's text says) as owned.
- Verified: run 20261212-015214, `scoop-app` and `choco-batch` PASS.

## sig-offline: setup pitfalls of the first runs (2026-12-12)
- `icacls` -> 1332 ("no mapping between account names and SIDs"). Cause: the guest's language is Russian, so `BUILTIN\Administrators` has another name. Fix: `*S-1-5-32-544` and `*S-1-5-18`. Verified: the next run's step passed and the file came back `unchecked/denied` from the elevated parent.
- The AuthRoot step found no System32 exe chaining to "Microsoft Root Certificate Authority 2011". Cause: Windows files chain to the 2010 root (through Microsoft Windows Production PCA); the 2011 root is for store and third-party code. Fix: the root is read from the chain of `ntdll.dll` and friends (every root found is recorded), then the first 600 files; the chain is retried because `X509Chain.Build` once returned false for every file in a run (run 043234). Verified: the run in 040512 found the 2010 root.
- Every positive control was silent. Cause: the sandbox had networking disabled; CAPI2 logged `NetworkConnectivityStatus 0` and error 0x8CA, and cryptnet does not try a URL when it thinks the machine is offline (not even 127.0.0.1). Fix: scenario key `network: true` turns the sandbox network on for `sig-offline` only; every lab name maps to 127.0.0.1. Verified: the controls of all five URL classes fire in runs 040512 and later.
- A product run failed with `smb=1`. Cause: SMBClient event 30833 for share `\VSMB-{guid}\...`, transport VMBUS, server 0.0.0.0 is the sandbox's own mapped-folder share (`C:\lab`, `C:\out`), not network traffic; it also appears in the logs before any product ran and in old image logs. Fix: such events are counted as `smbVsmb`; `smb` counts the others (the observer self-check read of `\\127.0.0.1\c$` gives `smb` 3). Verified: the data of 035313 (times, share name, transport).
- A product run failed with `capiNx=4`, another with `tcp80=1`. Cause: CAPI2 events of `powershell.exe` (`Set-AuthenticodeSignature` of the leaf copies, which logs AIA URL events) arrived after the snapshot, and `MpDefenderCoreService` made an OCSP request to a hosts-mapped name. Fix: CAPI2 events are counted per `ProcessName` (only `uni-lab.exe` counts against a product run), the listeners record the client's process (`tcp*Prod`: `uni-lab` or an unnamed client), and a 3 s settle comes before each snapshot. Verified: the product runs of 041832 are silent while the same window shows `capiOther` and a Defender `GET /ocsp/...`.
- The AuthRoot control saw nothing and the product answered `valid` with the root removed. Cause: the root came back from the cryptnet URL cache (`presentAfterProduct` true). Fix (not yet verified): the cold run and the control clear `certutil -urlcache * delete`, the cryptnet caches of the user, SYSTEM and LocalService, and `AuthRoot\AutoUpdate\EncodedCtl` after removing the root again.

## sig-offline: the AuthRoot control never fired (run 044355, 2026-12-12)
- Symptom: with the Microsoft root removed from Root and AuthRoot, the cryptnet URL caches and `EncodedCtl` cleared, the control (in-process WinVerifyTrust with the network allowed) made no request; the root was in the store again after each run, and the cold product run answered `valid`.
- Cause: not found. Windows (a service, not `uni-lab.exe`: CAPI2 shows `svchost` and `appidcertstorecheck` events) restores the root with no request from the process. The cache clear did execute (36 and 8 files removed, `EncodedCtl` present before: True).
- Fix: none possible from the product side; rule 37 reports the AuthRoot class as a known gap (the verdict stays PASS if every other rule holds) and the UI line claims revocation and issuer certificates only.
- Verified: raw data of run 044355 (`sig-offline.json` record fields `authrootPresent*`, `clearBefore*`); `lab/analyze.ps1 -RunDir` gives PASS with 1 known gap.

## A lone port range created through WMI failed with an empty message (lab `nsis-machine-svc`, firewall port lists)
- Symptom: run 20261212-073710 removed six firewall rules and restored five; `LabRange` (UDP, `LocalPort 7300-7310`) was `restore: failed` with an empty detail, "rule ids changed: 1".
- Cause: the create put every single option value into the WMI context as a plain BSTR, but `LocalPort` and `RemotePort` are `string[]` properties; the lists (string arrays) worked, the one-element value did not. The error had no message text, so the detail was empty.
- Fix: `LocalPort` and `RemotePort` always go as a string array (`wmi::variant(vals, array)`), and a WMI error without text shows its code (`WMI error 0x...`).
- Verified: run 20261212-073909 PASS, all six rules restored with their ids and equal bodies.

## A process cannot start with an AppContainer SID that was only derived (sig-container, runs 20261212-080431 and 083856)
- Symptom: `CreateProcessAsUserW` with `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` and the SID from `DeriveAppContainerSidFromAppContainerName` failed with 0x80070002 (ERROR_FILE_NOT_FOUND) for every image tried (`System32\cmd.exe` too), with the Low token, with no token, with and without `DETACHED_PROCESS`, and with an ACE for ALL APPLICATION PACKAGES on the exe, its folder, or a copy under Program Files.
- Cause: Windows needs the container's profile (the registry mapping and the folders `CreateAppContainerProfile` makes); a SID that was only derived has none. The same SID from a real profile starts `cmd.exe` and `uni-lab` with no ACE at all.
- Fix: the worker uses one fixed per-user profile `Uniinstaller.SigWorker` (`sig/proc.rs`, `ensure_container`: create, or derive on ERROR_ALREADY_EXISTS); no random per-worker SIDs. The uninstaller removes it (`--remove-sig-container`, docs/signatures.md).
- Verified: lab `sig-spawn-diag` matrix (guest only), then the stage 1 start of `sig-contain` with no ACE (run 20261212-084648).

## Windows PowerShell 5.1 guest script traps (sig-container)
- `@($list)` where `$list` is a `List[object]` throws "Argument types do not match" (use `.ToArray()`); `Get-Content -Raw` of an empty file gives AutomationNull and `([string]$x).Trim()` then fails with "cannot call a method on a null-valued expression" (use `"$x".Trim()`).
- `Stop-Job` on a job blocked in `Accept`/`Receive` hung the guest, so the listener jobs are left running (the guest shuts down at the end).
- One `Measure-Run` observation pass costs 35 to 67 s in the guest (event logs, pktmon, listener files), so the scenario runs over 20 minutes: start it with `-TimeoutMin 45`.
- Verified: the same lines reproduced in a local `powershell.exe` and fixed.

## Windows rewrites the Category of a tile key whose ID has a live link (registry-trail, run 20261212-145056)
- Symptom: rule 40's first run FAILED with "the scan changed the system" and "control object changed" for `Start\TileProperties\W~LabVendor.Shared|Category` and `W~Microsoft.LabTrail|Category` (the value hash changed between the native uninstall and the scan), although the product's scan only reads.
- Cause: after `uni-lab set-aumid` gave a link an ID, Windows (Start) rewrote the `Category` DWORD of the `W~<ID>` key about a second later; the keys of IDs whose links were gone (`LabVendor.LabTrail`) or that had no link (`LabControl.Other`) did not change.
- Fix: `inventory.ps1` lists the tile keys of the two IDs that live links carry by name only (`Add-Reg` with `NamesOnly`); the value is not a property of the product.
- Verified: rerun 20261212-145454 PASS (a trace Windows writes after a link has an ID is exactly the "Windows rewriting a trace" risk of docs/usage-traces.md: only a present app makes Windows write again, and a present app is blocked).

## Windows adds and removes empty locale folders of its own components (2026-12-12)
- Symptom: the 0.8 full run 20261212-170108 had `nsis-machine-svc`, `scoop-app` and `startup-toggle` FAIL by the snapshot rules (rescan, restore,
  startup deletion), 3 to 6 differences each, all of them empty `en-us` / `ru-ru` folders under Windows Media Player, Windows NT\TableTextService,
  Common Files\microsoft shared\MSInfo and Windows Defender Advanced Threat Protection; the rerun 20261212-180740 failed the same way. No restore
  point was made before the snapshots (the 2026-12-09 cause above), so the guest now does it in the background on its own.
- Cause: Windows' own servicing, not our code; the folders are empty and outside anything a lab program installs.
- Fix: `analyze.ps1` `Test-LocaleNoise` drops only the folder entries `<parent>\xx-yy` of those six parents from every snapshot; files inside are
  still compared, and rule 17 fails a removed item that covers or lies inside one of the parents. No other rule or path changed.
- Verified: re-analysis (`analyze.ps1 -RunDir`) of 20261212-170108 gives 34 PASS and 2 known RISK, of 20261212-180740 3 PASS.

## The guest's C:\ gives Authenticated Users DELETE, so no copy in the guest is Private (portable, runs 20261212-222157 and -223042)
- Symptom: lab `portable` row 1b (`uni uninstall --elevate` from the profile copy) answered with the location text; the diagnostic row 0 (`uni-lab location`, medium token) said `shared`, path `C:\`, for the shared, the profile and the read-only copy alike.
- Cause: the Windows Sandbox image's `C:\` carries an explicit ACE for Authenticated Users (S-1-5-11) with mask 0x1301bf and flags 0 (this folder only), which holds DELETE (0x10000, in `PARENT_DANGER`). A real Windows gives them only 0x4 (FILE_ADD_SUBDIRECTORY) on the root itself (measured on the owner's machine, docs/portable.md). The rule was right: every chain ends at `C:\`, so every chain was Shared.
- Fix: in the lab only. `lab/guest/portable.ps1` `Set-RootDefaultDacl` replaces that one ACE's mask by 0x4 and writes the DACL back with `SetFileSecurityW` (DACL only; unlike `Set-Acl`, `icacls` and `SetNamedSecurityInfo` it does not propagate to the tree). Every other ACE is kept. The SDDL before and after goes to `port-root-before.txt`, `port-root-after.txt` and the progress log; row 0a checks that no 0x1301bf ACE is left. `judge` and `PARENT_DANGER` are unchanged (CLAUDE.md rule 3).
- Verified: rerun 20261212-223319 PASS, all six rows (row 0: shared `shared`, profile `private`; docs/lab-scenarios-security.md).

## Rule 46 (lookalike): a single candidate has no `.Count` (PowerShell 5.1)
Symptom: run 20261212-230658 ended FAIL with "the look-alike row ... is not a candidate" for every expected row although the guest's `op-scan.json` held them. Cause: `$c = & $scriptBlock` unrolls a one-element array to the object itself, and a `PSCustomObject` has no `Count` in PowerShell 5.1, so `-not $c.Count` was true. The check that rows are NOT candidates wrapped the call in `@(...)` and passed vacuously. Fix: `$c46 = @(& $byPath46 ...)` in both positive checks. Verified: `analyze.ps1` on the same run folder gives PASS (no second sandbox run); every call of a scriptblock that returns a filtered list is wrapped in `@()` before `.Count`.

## Rule 39 (guard-junction): the client read the helper's guard flags before the helper set them
Symptom: the full run 20261213-000426 ended FAIL with "the helper started through a junction has RedirectionGuard flags '0'" although the helper's own `helper-serve.err` said `redirection guard: On`; earlier runs passed. Cause: `lab/guest/run.ps1` starts `helper-serve` and the client at once, and `helper_client` read `redirection_flags(server_pid)` as its first act. A helper started through a junction starts a little slower, so the read could land before the helper's first act turned the guard on. A race in the measurement, not in the product. Fix: the client polls the flags every 50 ms for up to 10 s until they are non-zero (`crates/lab/src/main.rs`); a helper that never sets them still reads 0 and fails. Verified: rerun 20261213-011618 PASS (`helperGuard` 1 for the junction-started helper).

## msix-provisioned stopped with "Illegal characters in path" (2026-12-16)
- Symptom: the full run 20261216-002825 gave ERROR for msix-provisioned: `Illegal characters in path.`, and every state after p0 was missing.
- Cause: the edit that added the NonRemovable drift check wrote a real line break into the path string (`"$out` + newline + `onremovable.json"`): the `\n` of `$out\nonremovable.json` was read as an escape by the tool that wrote the file. A string may span lines in PowerShell, so the parser check reports 0 errors.
- Fix: the path is on one line again. A parse check does not prove a lab script; a changed guest script needs its own scenario run.

## WiX rejected the permanent component with a second unversioned file (2026-12-17)
- Symptom. Building `labmsi-keep.msi` stopped at WIX0367 before Windows Sandbox launched.
- Cause. The component used an automatic GUID. Its key file and new companion file were both unversioned.
- Fix. Assign a unique fixed component GUID to `PermDir`. Keep its file key path, the permanent flag and the shared component's own GUID.
- Verified. WiX built the four packages and the guest installed `labmsi-keep.msi` in run `20261217-095522`.

## The guest rejected a valid MSI product code (2026-12-17)
- Symptom. Both lab installations succeeded in `20261217-095522`. The guest reported a missing product identity although the installer log showed the target's ProductCode.
- Cause. The row reader let the output of COM `Execute` and `Close` reach the PowerShell pipeline. The array used for the single-row check also counted method output.
- Fix. Cast both method calls to `[void]`, check the code itself and log the table counts. Read the input package before installation so a bad query fails early.
- Verified. Run `20261217-100040` read exactly one product code, 4 components, 7 files and 4 registry addresses. The code matched the independently captured manifest. Rule 50 and `msi-keep` passed.

## MSI with no installation folder left an unexplained startup value (2026-12-17)
- Symptom. `msi-bare-x86` kept `LabMsiBareTray`. The review did not show that the command pointed at an absent EXE.
- Cause. This value was created after installation, outside the package tables. The ordinary Run scan requires
  a folder or a picked file. The MSI supplied only a component key path.
- Fix. Report an exact direct command for the absent, unclaimed key file after candidate construction.
  Exclude a value already covered by an installation trace. Keep the candidate count and all removal rules.
- Verified. Run `20261217-103851` showed the exact user value once, with four other candidates. The value
  had the same type and contents in all six snapshots. `tests/msi.rs` also reproduces and checks the
  duplicate trace case, including a second value that must still appear. See [rule 51](msi.md#missing-msi-startup-target).

## A rescan released two registry trees but the lab counted eight gaps (2026-12-17)
- Symptom. `registry-trail` passed in `20261217-103851` with eight entries listed as left behind under
  `TileProperties` and `Notifications\Settings`. Both roots were offered on the second scan.
- Cause. The scenario marked both trees as gaps. It restored the first pass immediately after the rescan,
  and rule 13 listed the two roots, their children and their four values from the restored snapshot.
- Fix. Require the exact second selection, apply it in the guest and measure the difference from `s4r` to
  `s4b` separately. Keep the first-pass metrics. Old scenario files still use the original gap classification.
- Verified. [Rule 52](usage-traces.md#the-second-apply-in-registry-trail) passed in `20261217-111626`.
  Only those eight objects disappeared. The original snapshot was reproduced on restore.
  `lab/test-rescan-trees.ps1` rejects 22 invalid fixtures.

## Staged Store bundle displayed its technical name (2026-12-17)
- Symptom. `msix-provisioned` showed `UniinstallerLab.ProvApp` instead of `Lab Prov App` in `20261217-122246`.
- Cause. The package was staged for new users and unregistered for the current user. The package-name lookup requires a registration. The short manifest key alone was also insufficient for a direct file lookup.
- Fix. Use the checked [main resource index](provisioned.md#display-names-for-staged-packages) and a qualified resource key when the package lookup fails. Keep the existing fallback for unsupported or inaccessible resources.
- Verified. An SDK-generated index reproduced both failures and returned the expected Cyrillic text with the qualified reference. Three Rust tests cover mapping, file identity, bounds, sharing and redirected directories. Run `20261217-123552` resolved the guest bundle name. Rule 41 now reports only the missing Windows-publisher example. Both matching families on the host were blocked in the read-only list and card check.

## The staged-name test failed with an 8.3 temporary directory (2026-12-17)
- Symptom. `index_must_be_a_bounded_single_file_in_the_exact_package_directory` rejected its valid input when Windows supplied an 8.3 alias for `TEMP` and `TMP`, as it can on a GitHub runner.
- Cause. The fixture used the temporary directory directly as Program Files. Production uses a canonical known folder. The index guard correctly declined the short alias, which also made the negative junction test pass before it reached the junction.
- Fix. Canonicalize the simulated Program Files root in both fixtures, leave the production guard unchanged and explicitly reject the original alias when it differs.
- Verified. Two runs against one directory under its long name passed and both runs using its short alias failed. After the fix all three resource tests passed twice under each spelling.

## Two fixed NTFS volumes in Sandbox (2026-12-20)

- Symptom. A blank VHD attached successfully, yet the guest storage provider could not return a disk for it.
- Cause. The Sandbox provider did not expose the attached device through `Get-Disk`, even after polling.
- Fix. Build NTFS inside new private image files before attaching them. Verify distinct mounts, markers and GUIDs.
  A marker probe requiring DELETE also failed for the restricted token. Check its canonical name and read it
  with ordinary read access. Release each verified old letter before assigning it to the other image.
- Verified. [The volume scenario](lab-volumes.md) detached, swapped and returned both images with independent
  protected and medium-token checks.

- Symptom. A restricted console worker launched with `CREATE_NO_WINDOW` exited with `0xc0000142` at startup.
- Cause. This launch mode failed under the guest's restricted primary token before the driver wrote a report.
- Fix. Use the existing restricted window token with `DETACHED_PROCESS` and a file report for this worker.
- Verified. All four phase reports show integrity 8192, no elevation and success in the user store.

- Symptom. The installed executable and the companion portable executable differed in exactly three bytes.
- Cause. Bundling patches the Tauri bundle type from `UNK` to `NSS` in the NSIS payload.
- Fix. Require one exact marker, change that marker only in the expected in-memory bytes, then compare
  the complete SHA-256 digest and product version.
- Verified. The guest installed and removed the matching setup, launched portable and restored both objects.
