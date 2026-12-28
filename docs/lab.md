# Windows Sandbox lab

The lab that runs real installers inside Windows Sandbox: the commands, the guard, the host and guest split, snapshots and tracing. The scenarios and analyzer rules are in `docs/lab-scenarios.md`, for the store probe, helper, restore point, other users, RedirectionGuard, signatures and portable mode in `docs/lab-scenarios-security.md` and, for Store packages, launchers, the startup manager and browser extensions, in `docs/lab-scenarios-managers.md`.

[Two-volume quarantine](lab-volumes.md) covers the protected and user stores, losing or replacing a disk,
a full journal, interrupted moves, retention of backups after uninstall and a portable launch.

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
  `holders <op>`, `close-retry <op>`, `restore <op>`, `purge <op>`, `show <op>`, `startup list|set <id> on|off|delete <id>...` (docs/startup.md), `sig [--fresh] [--container|--low] <file>...` (the product's signature check through its own worker, docs/signatures.md; the container is the default), `sig-contain <container|low> <action>...` (probes run inside a worker of either kind: `read:`, `list:`, `tcp:`, `udp:`, `dns:`, `pipe:` incl. `@other`, `@decoy-no-ace`, `@decoy-ace`, `openproc:`, `listpipes`; scenario `sig-container`), `sig-probe-worker <pipe>`, `sig-spawn-diag` (a matrix of tiny container starts incl. a derived-only SID, which cannot start a process), `sig-container-remove` (the uninstaller's profile removal), `sig-control <file>...` (lab-only in-process WinVerifyTrust with revocation and the network allowed, the positive control of `sig-offline`) and `sig-worker <pipe>` (the worker; no guest check, it only verifies a handle it is given), and for RedirectionGuard `policy <pid>|self` (the process's policy flags, elevation and integrity), `spawn-medium [--window] <exe> [<arg>...]` (a program with a standard user's primary token: used for lock holders and portable checks, with [a per-user default ACL for the portable window](bugs-lab.md#portable-webview2-could-not-create-its-sandboxed-child-processes)), `plant <link> <target>` (a junction made in process by that user), `guard-probe <out-dir>` and `guard-child <path>`. The commands that read or change the system run with the guard on (`GUARDED` in `crates/lab/src/main.rs`; the helper turns it on itself); `hello` is a helper-client kind that only connects. Exit codes: 2 = refused by the guard, 99 = the deliberate kill of `--crash-after-first-move`, 1 = error.
  `apply` policies: `default` is the product's pre-ticked set (since the simplify review every unblocked row, so `default+reverts`, `default+system` and `default+lookalike` select the same rows; the names stay for the scenario files); `unblocked` ticks every candidate without a hard block and without
  `UserDataLikely`, like a user who ticks everything the product does not warn about.
- A scenario with `"network": true` gets `<Networking>Default</Networking>` in its `.wsb` (every other scenario has networking disabled). Only `sig-offline` uses it: Windows skips every URL retrieval when it believes it is offline, so no positive control could fire; every lab name in that scenario maps to 127.0.0.1.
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
- The [installed](explorer-menu.md) and [portable](portable.md) window scenarios declare `requireWindow`.
  Missing rows and gaps fail new runs. Reanalyzing a pre-change run preserves its original window gaps.
  `powershell -NoProfile -ExecutionPolicy Bypass -File lab/test-window-launch.ps1` tests both formats on synthetic host data.
  For a version mismatch see [the guest WebView2 notes](bugs-lab-scenarios.md#webview2-in-windows-sandbox).
- Registry mentions (rule 49 in `docs/lab-scenarios.md`) use the shipped `uni mentions` on the guest operation and the guarded
  `uni-lab mention-fixture` command on a separate seed. The host checks both JSON files with `lab/mention-rules.ps1`.
  `cargo test -p uni-lab` also exercises the fixture and the host predicates without starting Windows Sandbox.
- [MSI table comparison](msi.md#msi-table-comparison), rule 50. The guest exports selected columns of the lab input MSI.
  `lab/msi-tables.ps1` compares them with the captured key paths and inventory on the host. `cargo test -p uni-lab`
  exercises the comparison on synthetic snapshots. [Rule 51](msi.md#missing-msi-startup-target) checks the
  x86 Run report and the original value across apply and restore.
- Manifest classes: `owned` (left behind by the app, the product may remove it), `userdoc` and `control` (must survive), `gap` (known,
  not handled). Verdicts: ERROR, FAIL, RISK, PASS; the rules are in `lab/analyze.ps1` and summarised in `docs/development.md`.
- Snapshots: `s0` baseline, `s1` after installs, `st` (trace scenarios) right after the traced install, `s2` after the native uninstaller, `s3` after the scan,
  `s4a` after a killed apply, `s4` after apply, `s4r` after the rescan, `s4b` after a second apply in `registry-trail`, `s5` after restore.
- [Rule 52](usage-traces.md#the-second-apply-in-registry-trail) checks `rescanTrees` in `registry-trail`.
  Only the two expected HKCU usage trees may be selected in the second plan. The first-pass totals stay
  comparable with earlier runs. `rescanTrees` in the scenario report covers the extra two items separately.
- Tracing in the lab: `uni-lab trace <installer>` runs `trace::installer_launch`, `begin`, `install` (timeout 300 s) and `finish` and prints the journal; it
  fails when the installer did not start, timed out or exited non-zero. A scenario with `"trace": true` has exactly one installer, may set pre-existing state
  with `before_install` (same actions as `after_install`, run before `s0`), the manifest class `revert` (values the install overwrites and the product should
  restore) and the policy `default+reverts` (the preselection plus every unblocked revert). The NSIS test app gets `MODIFY` (points two vendor values at
  itself) and `BACKGROUND` (creates `{PF86}\Other Updater` and changes an unrelated value, a stand-in for a background writer); both are used only by
  `labtrace.exe`. The inventory also covers `LocalLow`.
- Scenarios, analyzer rules and the measured runs (trace, services and tasks, locked files, registry traces, firewall, store probe, helper restore, restore point, other users, hidden entries, MSI, purge): `docs/lab-scenarios.md` (store probe, helper restore, restore point, other users, guard-junction, signatures and portable: `docs/lab-scenarios-security.md`); Store packages, launchers, startup manager, browser extensions: `docs/lab-scenarios-managers.md`.
- Rule 46 (`lookalike`, docs/lookalike-names.md): the look-alike folders of an uninstalled program are offered in the guest (`allow_in_guest`), selected by the policy `default+lookalike`, removed and restored; the `otherVendor` and `squashed` rows are Weak and pre-ticked (D1; the blocked rows never are), the `suffix` row is only reported, the folder under a parent named like another listed program and the Epic records folder are blocked, and the controls and their `keep.txt` sentinels survive.
- See [lab shortcuts](shortcuts-lab.md) for known limits.

## Published packages

After a release, place the downloaded `Uninstaller_X.Y.Z_x64-setup.exe` and `Uninstaller_X.Y.Z_x64_portable.zip`
in `target\releases\vX.Y.Z`. Versions before 0.24.0 use the original `Uniinstaller_` prefix for both files.
The host checks the names for the requested version, and the guest checks product metadata and window title.
For 0.15.0 use

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -ReleaseTag v0.15.0
```

This is a separate manual check. It cannot be combined with `-Scenario` and is excluded from default runs.
The host needs the GitHub CLI. It reads stable release metadata from `takeshilp/uniinstaller`, checks the tag, unique asset names,
sizes and SHA-256 digests on the staged copies, and stops before launching Sandbox on a mismatch. The same Cargo package set,
target and static runtime as the ordinary lab allow the driver to reuse its cache. Only `uni-lab.exe` comes from that build.
The installer and ZIP stay intact on the host. This command neither publishes files nor verifies the updater signature.

One offline guest checks both hashes again. Rule 53 requires four steps.

1. Unpack only `portable` (empty), `uni.exe` and `uniinstaller.exe`. Check the GUI product version, CLI exit code and first line of `uni --version` against the tag.
2. Launch the portable window as a standard user and find the visible Settings button through UI Automation. Verify the portable WebView2 profile and absence of installed AppData directories.
3. Check the installer version, install silently and require exit 0. Verify the installed GUI and CLI versions and identical CLI hashes across packages.
4. Launch the installed window as a standard user and verify the same visible control and the installed profile.

`target\lab\out\<run>\build.txt` identifies the input files. The summary in `_results\release-packages.md` links to the full guest report.
A missing step, skipped check, unexpected version or failed start fails the run. The ordinary pre-release lab and the signed update checks remain separate.
`cargo test -p uni-lab host_rules_require_installed_and_portable_windows` covers staging, version mismatch and incomplete reports without a network or guest.
