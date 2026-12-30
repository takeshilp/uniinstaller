# Bugs and pitfalls: the lab, Windows Sandbox and PowerShell

The Windows Sandbox lab, its scenarios and the PowerShell 5.1 scripts. Entry template: symptom, cause, fix, how it was verified. The findings of single lab scenarios are in `docs/bugs-lab-scenarios.md`.

## Checking published versions and hashes from a test process

- Symptom. Both 0.15.0 CLIs returned 0 but the package check rejected their versions in 20261220-034156.
  A test report with a boolean version and release metadata with a boolean tag both passed literal comparisons.
  A direct host fixture run passed while `cargo test -p uni-lab` could not resolve `Get-FileHash`.
- Cause. In 0.15.0 `--version` fell through to the usage screen, whose first line contained the correct version.
  When the left operand is a boolean, PowerShell converts the expected nonempty string to true.
  Windows PowerShell launched as a child of Cargo did not auto-load the utility module function.
- Fix. Require the exact first line and exit code. The current CLI prints only the version for `--version`.
  Require strings for release tags and versions before comparing them. Load the utility module from `$PSHOME` in the host staging script.
- Verification. `cargo test -p uni-cli --test read_stores` exercises the one-line response with no store.
  `cargo test -p uni-lab` checks staging with inert files. Run 20261220-034358 passed all four checks with the original 0.15.0 packages.

## Portable WebView2 could not create its sandboxed child processes

- Symptom. Run 20261220-032429 found the correct runtime and created the portable profile. Window creation then
  failed with `0x80010108`. The same binary and runtime worked in the guest runner's original context.
- Cause. The log showed repeated GPU child launch failures with [Chromium result 49](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/sandbox/win/src/sandbox_types.h).
  The guest's filtered Medium token inherited a default DACL that granted full access only to Administrators and SYSTEM.
  The Administrators SID was deny-only. A read-only probe in the guest demonstrated that both the process and its child
  were denied the [self-token access requested by Chromium](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/sandbox/win/src/restricted_token.cc).
- Fix. `uni-lab spawn-medium --window` starts from the same restricted token. It sets the default DACL for new objects
  of that process to the current user and SYSTEM. It does not change the runner's token, existing ACLs or browser sandbox settings.
  All other launch paths keep their original ACLs. The app does not ship `uni-lab`.
- Verification. The probe succeeded in both processes with the window token, and the portable page reached `app_info`.
  `cargo test -p uni-lab` checks the SID, integrity, elevation and privileges and refuses the new option outside the guest.
  The normal `portable` scenario checks the token before accepting the GUI result. See [the runtime mismatch](bugs-lab-scenarios.md#webview2-in-windows-sandbox).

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

## NSIS optional data removal in a hidden guest window (2026-12-20)

- Symptom. The [volume test](lab-volumes.md) could not find the uninstall checkbox. Opening the hidden
  window by handle exposed its controls, but requesting the UI Automation Invoke pattern failed.
- Cause. The hidden dialog had no usable `Process.MainWindowHandle`. Its app data control was exposed
  as a Button by name, and the Uninstall button had no Invoke pattern.
- Fix. Identify the guest installation's own process, dialog, control names and action ID. Set and read
  the checkbox as NSIS does, then address only the verified button. Check the process exit and both
  marker files so skipping the optional cleanup cannot pass.
- Verified. A silent uninstall left both journals intact. A second install followed by optional data
  removal cleared both markers. Both original objects were restored after the portable startup and
  disk reconnection.

## Live preview probes still assumed Safe-only selection

- Symptom. The read-only list and preview test rejected a valid guest plan at the first selected Review or Weak row.
- Cause. Its assertion predated [D1 and the exceptions](safety.md). The regular scan fixtures and lab rule 47 already required the newer policy.
- Fix. Check the initial selection in both directions, independently of the production selector. Require consistent blocks and tiers, clear linked blocked records and incomplete plans, and exempt distant trace-only rows from preselection.
- Verified. A fixture detects both wrong tick states and inconsistent blocks. The read-only probe checks the guest list without applying the plan.

## Forced scan probe rejected an eligible row

- Symptom. A disposable folder with an inert file stopped the read-only forced scan probe at its first tick.
- Cause. Its assertion and the rule 16 summary still assumed an empty default selection.
- Fix. Check rule 47 and require an uncorroborated plan. Keep the independent ban on Safe candidates.
- Verified. The guest probe uses an inert directory and never starts an uninstaller. The forced scan fixtures cover blocked, Review and Weak rows.

## Service and task probe rejected preselection

- Symptom. A real guest preview failed when an eligible service or task appeared. The printed total included programs whose previews had failed.
- Cause. The diagnostic equated a default tick with consent to apply a system change.
- Fix. Check the initial plan against rule 47. Count successful previews separately and reject an empty scan. Keep the system confirmation and the apply-time checks unchanged.
- Verified. The fixture checks both services and tasks with a complete and an unread inventory. The guest probe enumerates their plans without applying them.

## Windows Installer probe contradicted the manifest fixtures

- Symptom. The live counter rejected ticks that the manifest fixtures require for unblocked Review and Weak rows.
- Cause. Its selection assertion still used the policy from before D1.
- Fix. Check the whole initial selection and retain the independent Safe-tier prohibition for Windows Installer evidence.
- Verified. The manifest fixtures exercise 35-point and 50-point selections and the Safe ceiling. The guest counter can have no matching products.

## Listed game preview used the old selection policy

- Symptom. The Steam reader accepted only Safe ticks and could miss an unticked eligible row.
- Cause. The listed-game registration block had been conflated with a blanket selection rule.
- Fix. Check rule 47 for the whole plan and retain the explicit AppStillInstalled assertion on the listed game's key.
- Verified. A seeded library checks the listed game's key without running a launcher. An empty Windows Sandbox library provides no real game coverage.

## A fast guest check could lose its exit code in Windows PowerShell

- Symptom. The guest wrote a valid check report, but the missing exit code stopped a volume scenario before the first test volume was created.
- Cause. With redirected output, a short process started with `Start-Process -PassThru` could exit before its handle was retained. A later `WaitForExit` could then leave `ExitCode` null.
- Fix. Start just the initial check with `Process.Start`, drain both redirected streams asynchronously, keep the original handle through the wait and require an integer zero. Keep the identity, token, marker and report checks.
- Verified. In Windows Sandbox with PowerShell 5.1 the previous launch lost the code in all 45 delayed reads, including 15 refusals. The revised launch preserved all 90 immediate and delayed results. The volume scenario passed all five stages. Fixtures reject missing, null, boolean, string and nonzero codes.
