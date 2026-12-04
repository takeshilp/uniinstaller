# Bugs and pitfalls

Verified pitfalls and fixed bugs. Entry template: symptom, cause, fix, how it was verified.

## `start /b <file>.bat` leaves a `cmd /K` behind (test fixture)
- Symptom: `tests/native.rs::waits_for_child_after_root_exits` never finished.
- Cause: `cmd /c start "" /b child.bat` runs the batch file through `cmd /K`, which stays open forever.
- Fix: launch `start "" /b cmd /c "<bat>"`.
- Verified: the native test suite passes in about 5 s.

## windows-rs hides `ShellExecuteExW` behind a feature
- Symptom: `unresolved imports SHELLEXECUTEINFOW, ShellExecuteExW`.
- Cause: they need `Win32_System_Registry` as well as `Win32_UI_Shell`.
- Fix: add the feature to `crates/core/Cargo.toml`.

## Name variants ending with a dot are dropped
- `Acme, Inc.` is not usable as a folder-name variant (trailing dot is an alias vector); only the stripped `Acme` is kept. This is intended.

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

## The msiexec uninstall confirmation is not a plain `IDYES` message box
- Symptom: `msi-*` scenarios ended `native.timedOut` after 300 s; `clicks.log` only said "seen 'Windows Installer' (#32770)".
- Cause: `command::parse_with` rewrites msiexec to `/X{GUID}` without `/quiet`, so Windows Installer shows its own confirmation dialog
  ("Are you sure you want to uninstall this product?"). Its buttons are controls 3001 (Yes) and 3002 (No), there is no control 6, and the
  texts follow the UI language (here Russian).
- Fix: `lab/guest/clicker.ps1` posts `WM_COMMAND` for control 6, or 3001 when 6 is absent, and logs the children of every dialog it does not answer.
- Verified: `msi-located` and `msi-bare-x86` finish; `clicks.log` shows "posted Yes (id 3001)". Note for the product: a real user sees this dialog too,
  and the running screen has no way to answer it for them.

## `HKLM\...\CurrentVersion\App Paths` is mirrored between registry views (lab analysis)
- Symptom: `nsis-machine-svc` FAIL "apply report does not match reality": two ids vanished that no item reported, plus an "unclassified" hklm32 object.
- Cause: the guest inventory lists the key in both the 64-bit and the 32-bit view with identical content, because Windows mirrors App Paths.
  The product offers both views as separate candidates; removing the 32-bit one removes the 64-bit one too, and the second item ends
  `notFound` ("already gone"). The Run key is not mirrored.
- Fix: `analyze.ps1` folds `hklm32:...\app paths\...` ids onto `hklm64` (inventory, manifest, candidates, items). The duplicate offer itself is harmless and not a finding.
- Verified: `nsis-machine-svc` PASS after the change; the other scenarios unchanged.

## Lab manifests: files of the app inside a folder that is "control" because of a neighbour
- Symptom: `shared-suite` and `two-versions` ERROR "control/userdoc object missing after the native uninstaller".
- Cause: `{PF}\Lab Vendor\Lab Suite` is `control` (it holds the plugin), so the suite's own `labsuite.exe`, `uninstall.exe` and the Start Menu
  link `Lab Vendor\Lab Suite.lnk` inherited the class, although the native uninstaller legitimately deletes them (same for `Lab Editor 1.lnk`).
- Fix: explicit longer `owned` patterns for those objects. The `control` entries (the plugin, Editor 2, shared folders, keys) are unchanged.

## `lab.ps1 -File ... -Scenario a,b` arrives as one string
- `powershell -File` does not split the comma list; `lab.ps1` now splits it itself.

## Registry of a nested app offered with the suite (lab `shared-suite`)
- Symptom: lab run `20261118-021251` ended RISK with 5 false deletions: the host suite's scan offered `HKLM\SOFTWARE\Lab Vendor\Lab Suite`
  (its tree holds a `Plugin` subkey with `InstallDir`), `App Paths\labplugin.exe` and the `Run|LabSuitePlugin` value without a block, and the
  `unblocked` policy removed the plugin's registry entries while the plugin was still installed.
- Cause: `scan::evaluate` checked registry targets only by shape (`registry_blocks`) plus `AppStillInstalled`. Nothing looked at what a key tree or
  a Run value points to, so entries that reference another installed app's folder passed. The shortcut-target check lived only in `scan()`
  (not in `evaluate`), so apply never recomputed it.
- Fix: `Anchors::referenced_in` (`safety.rs`) checks every REG_SZ, REG_EXPAND_SZ and REG_MULTI_SZ text of a key tree and of a Run value against other
  apps' install dirs, in `scan::evaluate`, so scan and apply share it. Exemptions: the target's own Uninstall entry (a launcher's uninstaller
  may live in another app's folder; the real-machine check showed Visual Studio Build Tools hit this), an app whose folder holds ours, and drive
  or protected roots. Other apps without InstallLocation are seen through a derived folder (uninstaller's folder when the icon sits beside it); using
  their file anchors instead would block Steam's own key. The shortcut-target check moved into `eval_path` and fails closed (`Unverifiable`)
  when the link cannot be read.
- Verified: tests `nested_app_registry_is_shared`, `nested_app_without_install_location_is_shared` and `broad_install_location_does_not_claim_references`
  (`tests/scan.rs`) and `apply_recomputes_shared_blocks` (`tests/ops.rs`: two apps registered between scan and apply, the offered key and link
  ended `Removed` before the fix and `Blocked` after). Before the fix the first two failed at their first assert with `[]` (no blocks) and the ops
  test with `left: Removed, right: Blocked`; the third guards the root exemption (it fails when the exemption is removed). Read-only run of every real
  app's preview before and after (92 apps, about 2250 candidates): no candidate changed. Lab runs `20261118-141244` (`shared-suite,two-versions`)
  and `20261118-141622` (all eight): `shared-suite` PASS, 0 false deletions, 4 found, 1 missed (the key's own `InstallDir` value, inside a key that is
  now blocked as a whole), 4 removed; the other six rows and their Candidates tables equal run `20261118-021251`.

## Version-neutral settings offered while another version is installed (lab `two-versions`)
- Symptom: lab run `20261118-021251` ended RISK with 4 false deletions: for "Lab Editor 1" the scan offered `%APPDATA%\Lab Vendor\Lab Editor` and
  `HKCU\Software\Lab Vendor\Lab Editor`, which "Lab Editor 2" uses, and the `unblocked` policy removed them.
- Cause: `scan::name_variants` strips the version, so "Lab Editor 1" and "Lab Editor 2" both derive the name `Lab Editor`, and sections E/F turn it into
  a settings folder and key. `anchors_of` only knew other apps' install folders, uninstaller exes and icons, so nothing said that another installed app
  derives the same location.
- Fix: `anchors_of` adds every other app's existing settings folders and Software keys, derived with the target's own rule (`scan::name_pairs`,
  shared by sections E/F). `covering` blocks a path that equals or holds such a folder, `Anchors::key_holding` a key that equals or holds such a key.
- Verified: tests `version_neutral_settings_are_shared` (`tests/scan.rs`, failed at `shared(neutral)` with `[]` before the fix), `anchors_settings_rules`
  (`safety.rs`) and the key part of `apply_recomputes_shared_blocks`; no real candidate changed (see above); lab run `20261118-141622`:
  `two-versions` PASS, 0 false deletions, 5 found, 2 missed (files and a value inside the now-blocked shared folder and key), 5 removed.

## Black window when the app is started from an agent shell
- Symptom: release 0.1.1 started with `Start-Process` from the Claude Code PowerShell tool showed an all-black window with no title bar or
  buttons; no `msedgewebview2.exe` child stayed alive.
- Cause: the WebView2 browser process crashed about 3 s after start (dump in `%LOCALAPPDATA%\io.github.takeshilp.uniinstaller\EBWebView\Crashpad\reports`);
  the dump carries the agent session's environment (`CLAUDE_CODE_SESSION_ATTENDED=1`), so it inherited the restricted agent shell. Not an app defect:
  the same build started from the Start menu worked, and 0.1.0/0.1.1 rendered normally inside Windows Sandbox.
- Fix: none in code. Start the installed app from the Start menu (or ask the owner to); for dev runs use `npm run tauri dev`.
- Verified: 2026-11-18, the owner started 0.1.1 from the Start menu and the UI rendered; the elevation check ran in that instance.
- Dev runs from an agent (2026-12-03): `npm run tauri dev` started with `Start-Process` showed the same black window (a crash dump 3 s after start, no
  `msedgewebview2` of the app). The same command started through WMI rendered normally and answered UI Automation (the process is not a child of the agent shell):
  `Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = 'cmd.exe /c "set UNIINSTALLER_SANDBOX=<dir>&& set PATH=<cargo>;<nodejs>;%PATH%&& cd /d <repo>&& npm run tauri dev > <log> 2>&1"' }`.
  Stop it with `taskkill /PID <cmd pid> /T /F`, then `sandbox-clean`.

## Opening the traced program froze the GUI (install tracing screen)
- Symptom: after "Журнал установки сохранён" the button "Открыть программу" did nothing and every later click was dead.
- Cause: the handler cleared `state.trace` before switching the view; `render()` still ran the `trace` view with `state.trace === null` and threw.
- Fix: the handler only calls `openCard` (which changes the view first) and leaves `state.trace` alone.
- Verified: found by walking the sandbox GUI with UI Automation; after the fix the same walk opens the card with the journal strip.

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

## Hidden programs were not other apps (lab `shared-suite-hidden`)
- Symptom: with the nested plugin registered as `SystemComponent=1`, lab run `20261118-235415` ended FAIL: the suite's scan offered the plugin's Run value, its
  App Paths key, both links and the suite key holding `Plugin` without a block, and the `unblocked` policy removed them (7 RISK lines), plus the emptied
  `Lab Vendor` Start Menu folder.
- Cause: `ops::others` used the Apps & Features list, so `list_apps` never showed hidden entries and their folders, settings and Uninstall keys were no anchors.
- Fix: `list_apps(env, true)` in `ops::others` (scan and apply); hidden entries are listed on request and need `hidden_ok` to be uninstalled.
- Verified: `hidden_app_is_another_app` (`tests/scan.rs`) failed at its first `shared(...)` assert with `[]` and `apply_sees_hidden_apps` (`tests/ops.rs`) with
  `left: Removed, right: Blocked` before the fix. Real data before and after (94 programs, 2228 lines): one candidate changed, PowerToys' settings folder Weak to
  Blocked. Lab run 20261119-000039: `shared-suite-hidden` PASS and its Candidates table equal to `shared-suite`.

## Forced removal: the language folders of Windows components appear and vanish right after an MSI install (lab `force-msi-bare`)
- Symptom: the first run of `force-msi-bare` (a scenario that must change nothing, the force check says `listed:installer`) was FAIL "a failed begin changed the system (6 differences)":
  `...\Windows Media Player\en-us`, `...\Windows NT\TableTextService\ru-ru`, `...\Windows Defender Advanced Threat Protection\en-us`, `...\Common Files\Microsoft Shared\MSInfo\ru-ru`
  (both Program Files folders). It repeated on a second run (runs 20261119-124815 and the single-scenario rerun); a later full run (20261119-125520) did not show it.
- Cause: not the product (`uni-lab force` exits 3 right after the read-only check). These are the unreadable language folders the guest inventory already lists as `e` lines (see "Lab observations");
  right after an MSI install the inventory lists them as folders in `s1` and not at all in `s5`.
- Fix: the s1/s5 comparison of an `expect_force` scenario (`analyze.ps1`, rule 16e) skips ids the inventory reported as unreadable. Re-analysing the same run: PASS.
- Verified: `lab/analyze.ps1 -RunDir` on the failing run gave PASS; the other three `force-*` scenarios were unaffected.

## Scenario JSON written through a shell heredoc loses its backslashes
- Symptom: the first lab run of the four `force-*` scenarios ended ERROR for all of them: "analyzer failed: Unrecognized escape sequence" while reading `scenario.json`.
- Cause: the files had been created with `cat <<EOF` from an agent shell that halves every double backslash, so the JSON string `"{LOCALAPPDATA}\\Programs"` became `"{LOCALAPPDATA}\Programs"` (an invalid escape); the guests ran against the broken copy and did nothing useful.
- Fix: write scenario files with a file-writing tool and check them with `python -c "import json,sys; json.load(open(sys.argv[1]))" <file>` before a lab run.
- Seen again while adding services: Rust and Python source pasted through a heredoc lost its double backslashes (`'\\'` became `'\'`, `"\\Microsoft"` became `"\Microsoft"`). Most of it failed to compile, but
  a char literal that still compiled would have changed behaviour silently. Write source edits with the file tool (or a script file written by it) and read the diff for every `\`.

## Forced removal: the component scan is slow in a debug build
- Symptom: the read-only probe took 9 to 14 s per check that reached the Windows Installer rule (budget 3 s) on the owner's machine (25,087 component keys, 25,418 values).
- Cause: `winreg` and `windows` are unoptimised in the dev profile; the same code takes 1.8 s in a release build (2.3 to 2.7 s for a whole check). Opening the component keys with `KEY_QUERY_VALUE` instead of `KEY_READ`
  and decoding the enumerated values instead of reading each one again saved about 15 %.
- Fix: none beyond that; the shipped app is a release build. The GUI shows a spinner while it checks. Cache the scan per session if it ever matters (shortcut 6 of "Forced removal").
- Verified: `real_system_force_probe` on `C:\Program Files\nodejs` and `...\MSBuild`, debug 9.5 s, release 1.9 s.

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

## Machine-wide commands were judged in the user's environment
- Symptom: found by the planner and the critic before the HKLM shells were built, not reported by a user: an HKLM file-type command such as `"%ProgramFiles%\Vendor\app.exe" "%1"`
  was expanded with the process environment, so a `ProgramFiles` (or any other name) set in `HKCU\Environment` could make a live command look dangling, and a per-user variable
  (`%LOCALAPPDATA%`) meant a different file for each user. The same held for service images, task actions, HKLM Run values and App Paths.
- Cause: `registry::val_text`, `expand_env` and `sysobj::image_text` all used the process environment.
- Fix: `expand.rs`: the system environment block (`CreateEnvironmentBlock` without a token, minus `USERPROFILE` and `USERNAME`, which hold the Default profile and SYSTEM) for machine-wide
  text, the principal for a task, and `expand_agreed` for a removal decision (a variable whose value depends on the user is `Unsupported`); the store's `env_mismatch` also checks the six Program
  Files names against HKLM. Windows' expansion rule was measured with a test: an undefined `%name%` stays as typed and its closing `%` may open the next pair (`%nosuch%SystemRoot%` expands
  `SystemRoot`).
- Verified: 2026-12-04, unit tests (the table of expansions, agreement with `ExpandEnvironmentStringsW`, the Program Files rows), `services_and_tasks_expand_by_their_principal`, and the read-only
  `real_system_expansion` on the owner's machine: 0 of 1,054 service texts and 0 of 172 task texts expand differently, 441 HKLM shells with a command, `expand_agreed` failed on none (docs/handlers.md).

## Restore reported Failed for items that were never removed
- Symptom: "Восстановить всё" on an operation whose HKLM items ended `AccessDenied` (no administrator rights) showed `Failed` for each of them, although nothing had been deleted; a Run value whose
  key had been removed in the meantime was written back by creating the key.
- Cause: `restore_registry` merged the backup into the key first and reported the write error; `registry::restore_value` created the key with its parents.
- Fix: compare first (`ops::restore_registry`): an equal key or value is `Restored` with the detail "was not removed" and no write; a partial key is merged and compared; `registry::restore_value`
  returns `ValueRestore` (`Written`, `Equal`, `Differs`, `KeyGone`) and a missing key is a `Conflict`, never recreated.
- Verified: 2026-12-04, `tests/ops.rs`: a deny-write ACL on a key (the old code ends `Failed` with os error 5 when the early return is switched off: negative control), a partial key, a Run value,
  a Run value whose key is gone; lab run 20261204-140212 (`nsis-machine-svc`, `nsis-user`, `crash-resume`): every restore ok, no item restored as "was not removed".

## `runas /trustlevel:0x20000` in the Windows Sandbox guest is not a standard-user token
- Symptom: the lab's restricted-token store probe (rule 20) reported `elevated: true`, `integrity: 12288`, `adminEnabled: false`, so `nsis-machine-svc` was ERROR in run 20261125-053514 (the other 14 scenarios PASS).
- Cause: SAFER "Basic User" only makes the Administrators group deny-only and removes privileges; the guest's UAC is off, so the token stays "elevated" at High integrity. It is not the medium-integrity token of a standard user.
- Second finding on the way to the fix: a token built in-process with `CreateRestrictedToken(DISABLE_MAX_PRIVILEGE, Administrators disabled)` plus the integrity level set to Medium had `integrity: 8192` and `adminEnabled: false`, but `elevated` was still `true` (run 20261125-061235): `TokenIsElevated` is a flag the restricted copy inherits from the elevated source and the integrity level does not change it.
- Fix: `uni-lab store-probe` builds the token itself (`lowtoken::restricted`: `CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE | LUA_TOKEN`, Administrators deny-only, `DuplicateTokenEx` as an impersonation token, integrity set to 8192, never above the process's) and runs the probe on its own thread under `SetThreadToken`, recording `elevated`, `integrity` and `adminEnabled` from that token; `run.ps1` no longer uses `runas`. Rule 20 is unchanged and also refuses a probe whose integrity is missing or at least 12288.
- Verified: the guest probe measured `elevated: false`, `integrity: 8192`, `adminEnabled: false`, every writable flag false, `manifestReadable: true` (run 20261125-061335, `nsis-machine-svc` PASS; full run 20261125-061421). Host unit test `medium_token_builder_only_lowers` in `crates/lab/src/main.rs`; with the integrity step removed it fails ("the requested level is applied", left 8192 right 4096).

## An application hive refuses a copy of a real NTUSER.DAT
- Symptom: `RegLoadAppKey` returned os error 1009 (`ERROR_BADDB`) on a byte-exact copy of a signed-out user's `NTUSER.DAT`; hives the tests made the same way loaded fine.
- Cause: confirmed only by exclusion: not the zero-length logs, not a damaged file (healthy base block, `offreg.dll` reads it); most likely the one-security-descriptor rule of application hives.
- Fix: none shipped; the feature (A2) was abandoned, see docs/profiles.md. A fixture hive is no proof that a real hive loads: measure on a real one in the lab first.
- Verified: lab guest runs 20261126-000810 and 20261126-145938.

## Settings popover: the rights status printed one letter per line
- Symptom: in the 360 px popover "не выданы" stood as a vertical column of letters, the grant button and the long paths ran out of the popover.
- Cause: the `1fr` value column of `.kv` has an automatic minimum and `dd` is a non-wrapping flex row, so a long `nowrap` button took the width and squeezed the `flex: 1` value.
- Fix: `minmax(0, 1fr)`; inside `#popover` the `dd` wraps and the button may take two lines. A new popover row with a button must be checked at the 360 px width.
- Verified: 2026-11-26, sandbox GUI at 1180x800 and 900x640, rights granted and not granted (UI Automation and window screenshots).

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
