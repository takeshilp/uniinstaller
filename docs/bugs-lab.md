# Bugs and pitfalls: the lab, Windows Sandbox and PowerShell

The Windows Sandbox lab, its scenarios and the PowerShell 5.1 scripts. Entry template: symptom, cause, fix, how it was verified.

## A console program under the lab's Medium primary token does not start (0xC0000142)
- Symptom: `uni-lab plant` made no junction: `cmd /C mklink /J` started with `CreateProcessAsUserW` and a restricted Medium primary token of the guest's administrator exited 0xC0000142 (`STATUS_DLL_INIT_FAILED`). GUI programs (the lock holders) started the same way work. Cause: a console program under a lower-integrity token cannot attach to or create a console from the elevated parent (with `CREATE_NO_WINDOW` too). Fix: the junction is made in process by a thread that impersonates the user (`paths::make_mount_point`, `FSCTL_SET_REPARSE_POINT`). Verified: lab `guard-junction` 20261212-142506, `an_in_process_junction_is_untrusted_too`.

## Windows Sandbox `.wsb` `<Command>` breaks on `&` and `<`
- Symptom: the sandbox refuses the configuration ("Line 12, position 31").
- Cause: the LogonCommand text is XML, so an inline command line with `&` or `<` is not well-formed.
- Fix: the command is a bare script path (`C:\lab\guest\run.cmd`, which launches `run.ps1`); `lab.ps1` XML-escapes the two host paths.
- Verified: smoke test and every lab run.

## Launching the sandbox with `cmd /c start` from an agent shell
- Symptom: a `WindowsSandboxServer` process without a client window, and no guest.
- Cause: `cmd /c start ... WindowsSandbox.exe x.wsb` from a non-interactive shell.
- Fix: `Start-Process <file>.wsb`, plus the pre-launch check in `lab.ps1` that refuses while any sandbox is listed.
- Verified: all lab runs; `wsb list` and the `WindowsSandboxRemoteSession` process both show a `.wsb`-launched sandbox.

## One sandbox at a time, nothing persists
- Only one instance runs; a second launch attaches to the first. `shutdown /s /t 5` in the guest closes it. Nothing survives except the
  mapped output folder, so every scenario is a fresh machine (about 30 s boot).

## Lab observations in the guest (first runs)
- The LogonCommand token is elevated (`check.elevated: true`, admin role), UAC is disabled there (`EnableLUA=0`,
  `ConsentPromptBehaviorAdmin=5`). Per-machine installs run without a prompt; UAC behaviour is not testable in the lab.
- A `<ReadOnly>true</ReadOnly>` mapping is enforced: writing `C:\lab\.probe` fails, `env.json` records `labWritable: false`.
- `wsb list` prints the GUID of a sandbox launched from a `.wsb`; `wsb list --raw` gives JSON. The running guest has the processes
  `WindowsSandboxRemoteSession`, `vmmemWindowsSandbox` and `WindowsSandboxServer` (the server stays after the guest closes; there was
  no `WindowsSandboxClient`).
- `Add-MpPreference -ExclusionPath` fails in the guest (localized message); installers still run, so it is only logged.
- Inventory noise: unreadable `en-us` / `ru-ru` language folders and one Defender policy key throw in the inventory (`e` lines, listed
  as `inventoryErrors`); they are stable across snapshots and do not affect comparisons.
- Guest `Add-Content` without `-Encoding` writes localized text in ANSI; the lab logs use UTF-8.

## PowerShell 5.1 traps hit while writing the lab
- A scriptblock created in a function and called after the function returned does not see the function's variables: use `.GetNewClosure()`
  (`analyze.ps1` class lookup failed with "cannot call a method on a null-valued expression").
- `$false` cannot be reused as a variable name (read-only automatic variable).
- Lab files must be ASCII-only (no BOM, read as ANSI) and must not use two variable names that differ only in case.

## Lab manifests: files of the app inside a folder that is "control" because of a neighbour
- Symptom: `shared-suite` and `two-versions` ERROR "control/userdoc object missing after the native uninstaller".
- Cause: `{PF}\Lab Vendor\Lab Suite` is `control` (it holds the plugin), so the suite's own `labsuite.exe`, `uninstall.exe` and the Start Menu
  link `Lab Vendor\Lab Suite.lnk` inherited the class, although the native uninstaller legitimately deletes them (same for `Lab Editor 1.lnk`).
- Fix: explicit longer `owned` patterns for those objects. The `control` entries (the plugin, Editor 2, shared folders, keys) are unchanged.

## `lab.ps1 -File ... -Scenario a,b` arrives as one string
- `powershell -File` does not split the comma list; `lab.ps1` now splits it itself.

## PowerShell 5.1: `@($a, $b + 1)` is `@(($a, $b) + 1)`
- The comma binds tighter than `+`: with `$a = 1; $b = 2` the expression yields `1, 2, 1`, not `1, 3`. Hit while measuring snapshot sizes with ad-hoc
  PowerShell; write `@($a, ($b + 1))`. Verified in 5.1.26100.

## Order of the "Applied items" table changed in two lab scenarios
- Symptom: `nsis-user` and `two-versions` Applied items tables list one registry key at another position than in run `20261118-141622` (statuses and
  Candidates tables are identical).
- Cause: `ops::target_rank` now applies registry keys shallow first (a revert first, then values, then keys, then paths), so a nested key ends `notFound`
  instead of depending on the order the ids were passed. Not a finding.

## Scenario files and 5.1 scripts: PowerShell reads a script without a BOM as ANSI
- Symptom: a helper script with Russian button names failed to parse (`Unexpected token`), the names showed up as mojibake.
- Fix: save helper scripts with non-ASCII text as UTF-8 with a BOM (the lab scripts stay ASCII-only, so they do not need one).

## Scenario JSON written through a shell heredoc loses its backslashes
- Symptom: the first lab run of the four `force-*` scenarios ended ERROR for all of them: "analyzer failed: Unrecognized escape sequence" while reading `scenario.json`.
- Cause: the files had been created with `cat <<EOF` from an agent shell that halves every double backslash, so the JSON string `"{LOCALAPPDATA}\\Programs"` became `"{LOCALAPPDATA}\Programs"` (an invalid escape); the guests ran against the broken copy and did nothing useful.
- Fix: write scenario files with a file-writing tool and check them with `python -c "import json,sys; json.load(open(sys.argv[1]))" <file>` before a lab run.
- Seen again while adding services: Rust and Python source pasted through a heredoc lost its double backslashes (`'\\'` became `'\'`, `"\\Microsoft"` became `"\Microsoft"`). Most of it failed to compile, but
  a char literal that still compiled would have changed behaviour silently. Write source edits with the file tool (or a script file written by it) and read the diff for every `\`.
- Seen again on 2026-12-09 (export of the program list): a quoted heredoc (`<<'PYEOF'`) feeding a Python script still turned `\t`, `\r` and `\n`
  inside the Rust and JS text into real tab, CR and LF characters (`rustc`: "character constant must be escaped", "bare CR not allowed"), and
  `\u` in a JS path into a syntax error. The quoting of the heredoc does not help here: write every script with the file tool, build control
  characters with `chr()`, and grep the result for bytes 0x09 and 0x0D inside lines.

## `runas /trustlevel:0x20000` in the Windows Sandbox guest is not a standard-user token
- Symptom: the lab's restricted-token store probe (rule 20) reported `elevated: true`, `integrity: 12288`, `adminEnabled: false`, so `nsis-machine-svc` was ERROR in run 20261125-053514 (the other 14 scenarios PASS).
- Cause: SAFER "Basic User" only makes the Administrators group deny-only and removes privileges; the guest's UAC is off, so the token stays "elevated" at High integrity. It is not the medium-integrity token of a standard user.
- Second finding on the way to the fix: a token built in-process with `CreateRestrictedToken(DISABLE_MAX_PRIVILEGE, Administrators disabled)` plus the integrity level set to Medium had `integrity: 8192` and `adminEnabled: false`, but `elevated` was still `true` (run 20261125-061235): `TokenIsElevated` is a flag the restricted copy inherits from the elevated source and the integrity level does not change it.
- Fix: `uni-lab store-probe` builds the token itself (`lowtoken::restricted`: `CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, Administrators deny-only, `DuplicateTokenEx` as an impersonation token, integrity set to 8192, never above the process's) and runs the probe on its own thread under `SetThreadToken`, recording `elevated`, `integrity` and `adminEnabled` from that token; `run.ps1` no longer uses `runas`. Rule 20 is unchanged and also refuses a probe whose integrity is missing or at least 12288.
- Verified: the guest probe measured `elevated: false`, `integrity: 8192`, `adminEnabled: false`, every writable flag false, `manifestReadable: true` (run 20261125-061335, `nsis-machine-svc` PASS; full run 20261125-061421). Host unit test `medium_token_builder_only_lowers` in `crates/lab/src/main.rs`; with the integrity step removed it fails ("the requested level is applied", left 8192 right 4096).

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

## `own-menu` step 5: the hand-off to a running window cannot be tested, WebView2 never starts in the guest (2026-12-11)
- Symptom: runs 20261211-214321, -215454, -220039 and -220345: steps 1 to 4 and 6 passed, step 5 ("a second process hands its path to the first window") found no pipe, and the Cyrillic step then waited 5 min for a second window that had opened itself.
- Measured: the first window stays alive (session 1, `MainWindowHandle` set, `Responding` true); the app log (`UNIINSTALLER_LAB`) ends at `stores done` with no `setup entered`; there is no `msedgewebview2.exe` process at all, no `EBWebView` data folder, no Crashpad dump, no Application Error or WER event; the runtime (157) is registered. The same with `Start-Process` and with `Win32_Process.Create` (the WMI start does not pass `UNIINSTALLER_LAB`, so it has no app log), and the same with the virtual GPU on (`lab.ps1 -VGpu`).
- Cause: not the product's hand-off. In the guest the WebView2 environment is never created. Tauri 2.12.6 builds the config windows before the user `setup` hook, and wry 0.57.2 (`new_in_hwnd`) waits on `webview2_com::wait_with_pump` with no timeout, so the process hangs without a window and the pipe (created in `setup`) never exists. This is the first lab scenario that starts the GUI at all.
- Fix: the lab only. Step 5 and the Cyrillic step are reported as a known gap "not verifiable: WebView2 did not start in the guest" when no pipe appears and the measured precondition holds (no `EBWebView` folder and no `msedgewebview2` process); analyzer rule 32 lists such rows under Known gaps and does not fail the verdict. If WebView2 did start and there is still no pipe, the row stays a FAIL. The diagnostics stay. The hand-off is an owner's manual check (docs/manual-checks.md, Explorer menu), and the pipe and peer logic is covered by `cargo test -p uni-core --test open`.
- Product side: the hang itself is a product weakness, so a startup watchdog now ends a process whose window did not open in 30 s after a message box (docs/explorer-menu.md, "The hang"). In the guest the box appears and is never clicked; step 5 lists the windows of the first process (class `#32770`) to prove it.
- Verified: the analyzer on a copy of run 20261211-220345 with the step 5 rows marked as gaps gives PASS, "11 steps, 0 failed, 2 known gaps"; runs 20261211-220916 and 20261211-221344 in the guest PASS with 2 known gaps (the second with the startup watchdog: its "Uniinstaller" message box, class #32770, is visible on the stuck window).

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
- Verified: rerun 20261212-223319 PASS, all six rows (row 0: shared `shared`, profile `private`; docs/lab-scenarios.md).

## Rule 46 (lookalike): a single candidate has no `.Count` (PowerShell 5.1)
Symptom: run 20261212-230658 ended FAIL with "the look-alike row ... is not a candidate" for every expected row although the guest's `op-scan.json` held them. Cause: `$c = & $scriptBlock` unrolls a one-element array to the object itself, and a `PSCustomObject` has no `Count` in PowerShell 5.1, so `-not $c.Count` was true. The check that rows are NOT candidates wrapped the call in `@(...)` and passed vacuously. Fix: `$c46 = @(& $byPath46 ...)` in both positive checks. Verified: `analyze.ps1` on the same run folder gives PASS (no second sandbox run); every call of a scriptblock that returns a filtered list is wrapped in `@()` before `.Count`.

## Rule 39 (guard-junction): the client read the helper's guard flags before the helper set them
Symptom: the full run 20261213-000426 ended FAIL with "the helper started through a junction has RedirectionGuard flags '0'" although the helper's own `helper-serve.err` said `redirection guard: On`; earlier runs passed. Cause: `lab/guest/run.ps1` starts `helper-serve` and the client at once, and `helper_client` read `redirection_flags(server_pid)` as its first act. A helper started through a junction starts a little slower, so the read could land before the helper's first act turned the guard on. A race in the measurement, not in the product. Fix: the client polls the flags every 50 ms for up to 10 s until they are non-zero (`crates/lab/src/main.rs`); a helper that never sets them still reads 0 and fails. Verified: rerun 20261213-011618 PASS (`helperGuard` 1 for the junction-started helper).
