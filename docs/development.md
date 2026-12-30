# Development

## Prerequisites
Windows 11 x64, Rust (stable, 1.90+ with the x64 MSVC target, edition 2024), Node 24 with npm,
Visual Studio 2022 Build Tools with x64 C++ and Windows SDK (`cl.exe` and `rc.exe`), Git and `gh` for releases.
The [classic Explorer menu](explorer-menu.md#current-registration) builds with the desktop crate.
`cargo test -p uniinstaller native_menu_selection_and_invocation` runs synthetic C++ checks only.
Keep `UninstallerMenu.dll` beside the build output until NSIS has packaged it. A portable ZIP still has three entries.
Never register a development DLL in a real profile.
Cargo lives in `%USERPROFILE%\.cargo\bin` and is not on PATH by default:
- Git Bash: `export PATH="$HOME/.cargo/bin:$PATH"`
- PowerShell: `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`

Environment variables do not survive between separate shell calls; set what a command needs in the same call.

The [mock window](ui-mocks.md) uses Python 3 and headless Edge. Node's built-in test runner checks the
standalone UI modules. Use `npm.cmd` in PowerShell when local policy prevents running the npm script.
See [snapshots](snapshots.md#checks), [views](program-views.md#checks) and [diagnostics](diagnostics.md#checks)
for the isolated 0.20 checks. The [0.21 batch checks](batch-recovery.md#checks) include the timing harness and seeded window.
The Windows Sandbox lab is separate from the seeded development sandbox.

See [performance checks](performance.md#checks) for the offline UI timing page, disposable history and journal
fixtures, and the read-only measurement of deferred icons and package sizes. Digest mode compares both the
historical decision rows and a separate ordered set of targets, evidence, selection and rights flags.

A toolchain binary can go missing while its `.pdb` stays (seen 2026-12-11: `clippy-driver.exe`, then `rustdoc.exe`, so doctests failed
with "the 'rustdoc.exe' binary ... is not applicable"). `rustup update stable --force` alone rolls back ("failure removing component ...
does not exist"); create an empty file at the missing path (`$(rustc --print sysroot)/bin/<name>.exe`) first, then run it.

## Build, test, run
```bash
npm install                                   # only @tauri-apps/cli
cargo test --workspace                        # fixtures only: temp dirs and HKCU\Software\uniinstaller-tests\<tag>
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p uni-core --test real_system -- --ignored --nocapture   # read-only, real machine
# The publisher check needs at least one unambiguous Windows-publisher entry in the provisioned list.
cargo test -p uni-core --locked --test real_system real_system_provisioned_windows_block -- --ignored --nocapture --exact
cargo test -p uni-core --test real_system real_system_snapshot_cost -- --ignored --nocapture   # install-trace snapshot cost: objects, ms, memory
cargo test -p uni-core --test real_system real_system_icons -- --ignored --nocapture   # icon of every program: icons, letters, ms
cargo test -p uni-core --test real_system real_system_lock_holders -- --ignored --nocapture   # Restart Manager, read-only: who holds NTUSER.DAT (ms, holders, reasons); UNI_LOCK_PATHS=<a;b> adds files of your choice. Never closes anything
cargo test -p uni-core --test real_system real_system_services_tasks -- --ignored --nocapture   # services and tasks: counts, ms, every candidate (read-only; run it elevated to see the admin-only keys)
cargo test --release -p uni-core --test real_system real_system_msi_counts -- --ignored --nocapture   # Windows Installer manifests: what they would add, counts and ms only (UNI_PREVIEW_HIDDEN=1 adds hidden entries)
cargo test --release -p uni-core --test real_system real_system_references -- --ignored --nocapture   # references into program folders: counts and ms only
cargo test -p uni-core --test real_system real_system_who -- --ignored --nocapture   # who references this file (docs/who-references.md): counts and ms only, read-only
npm run tauri dev                             # GUI; always through npm, plain `cargo run` gives a blank window
cargo run -p uni-cli -- list                  # read-only CLI on the real machine; `list --hidden` adds the SystemComponent entries
# compare counts and a digest of the same rows in memory, including read-only review probes (leave UNI_PREVIEW_DUMP unset)
UNI_PREVIEW_DIGEST=1 UNI_PREVIEW_REVIEW=1 cargo test --locked --release -p uni-core --test real_system real_system_preview_dump -- --ignored --exact --nocapture
# dry run of every program to a file (diff two dumps to see what a rule change does to real data; UNI_PREVIEW_HIDDEN=1 adds hidden entries):
UNI_PREVIEW_DUMP=<absolute file> cargo test -p uni-core --test real_system real_system_preview_dump -- --ignored --nocapture
# the same dump under RedirectionGuard (docs/redirection-guard.md): UNI_TEST_GUARD=audit logs event 31 for what it would refuse, enforce turns it on; run alone with --exact (irreversible for the process)
UNI_PREVIEW_DUMP=<absolute file> UNI_TEST_GUARD=enforce cargo test -p uni-core --test real_system real_system_preview_dump -- --ignored --exact --nocapture
# timing of every dry run and of the walks of the Program Files child folders (counts, ms and a walk digest only; compare runs taken back to back):
cargo test --release -p uni-core --test real_system real_system_preview_timing -- --ignored --nocapture
# roadmap 12 (docs/research-results.md section 12): the dump also for the scan a review runs (`ops::review_probe`; its lines start with `R<tab>`), timings of the review scan,
# the scheduled-tasks reader against the one-connection walk (equal result), and `batch::prepare` against the per-id `describe` (equal entries):
UNI_PREVIEW_REVIEW=1 UNI_PREVIEW_DUMP=<absolute file> cargo test --release -p uni-core --test real_system real_system_preview_dump -- --ignored --exact --nocapture
cargo test --release -p uni-core --test real_system real_system_review_timing -- --ignored --nocapture
cargo test --release -p uni-core --test real_system real_system_tasks_parallel -- --ignored --nocapture
cargo test --release -p uni-core --test real_system real_system_prepare -- --ignored --nocapture
cargo test --release -p uni-core --lib registrations_real_system -- --ignored --nocapture   # Windows Installer registrations: 1 thread against 8, equal result
```
Speed work is proved by equality first: build the previous commit and the new one (a `git archive` of the previous commit in a scratch folder with its own `CARGO_TARGET_DIR`), run both dumps (preview and review) back to back
(base, new, base): the new dump must equal at least one of the two base dumps (the machine can change in between: a running app's own references, new Steam folders). A difference the base build does not reproduce is a bug.
Timings are taken the same way, paired (base, new, base, new), release builds, on a quiet machine: no cargo build, no dev app, no lab and no other work running; say in the doc which numbers were taken under load.
RedirectionGuard rules for code (docs/redirection-guard.md): `Path::{exists, is_file, is_dir, try_exists, metadata, symlink_metadata, canonicalize}` and `fs::{canonicalize, exists}` are banned in every crate by `clippy.toml` (use `paths::look`, `look_link`, `present`, `absent`, `free`, `read_dir_opt`; tests allow them per file), and the source scan `paths::tests::no_metadata_existence_idioms` refuses `metadata(..).is_ok()` shapes. `tests/guard.rs` and `tests/guard_diff.rs` run guarded processes: one binary, one guarded process, never add an unguarded test there.

`uni show <id>` prints the parsed uninstall command, `uni plan <id>` a dry-run plan, `uni history` the History summaries and `uni history <op>` one operation in full. None changes anything
(`export_plan` and reports only write JSON under `%LOCALAPPDATA%\uniinstaller-data`).

## The sandbox (the only place destructive flows may run)
`UNIINSTALLER_SANDBOX=<absolute dir>` switches the whole app to fake folders under that directory and fake registry keys under
`HKCU\Software\uniinstaller-tests\sandbox`. A present but invalid value is an error, never a fallback to the real system.
```powershell
$env:UNIINSTALLER_SANDBOX = "$env:TEMP\uni-sandbox"; cargo run -p uni-cli -- sandbox-seed; npm run tauri dev
# ... walk through the flows; the title bar must show the ПЕСОЧНИЦА pill before any destructive click ...
$env:UNIINSTALLER_SANDBOX = "$env:TEMP\uni-sandbox"; cargo run -p uni-cli -- sandbox-clean
```
Seeded programs: Sandbox Notes (full flow), Sandbox Suite (shared and foreign-uninstaller blocks), Sandbox Shared Tool (stays
installed), Sandbox Orphan (batch uninstaller leaves its key), Sandbox Broken (launch error). Sandbox Notes also has a stand-in Windows service (`SandboxNotesSvc`, a key under the sandbox `Services` key) and
scheduled task (`\Sandbox Soft\Sandbox Notes Update`, a key under the sandbox `Tasks` key): the real Service Control Manager and Task Scheduler are never touched outside the lab (docs/services.md). Sandbox Notes also has stand-in references (two firewall rules, a ProgID and an Open With entry, two COM classes, an event source) under the sandbox `FirewallRules`, `Classes`, `Clsid32` and `EventLog` keys (docs/references.md); after Sandbox Notes' uninstall its two handler shells are offered in the group "Связи с файлами" (docs/handlers.md). "Sandbox System Component" is hidden and has no uninstall
command, so it appears only with "Показать скрытые". To walk the hidden flow on Notes, hide it first:
`reg add "HKCU\Software\uniinstaller-tests\sandbox\Uninstall\SandboxNotes" /v SystemComponent /t REG_DWORD /d 1 /f` (and the same for `Uninstall32`).
"Sandbox Portable" (folder `users\me\AppData\Local\Programs\Sandbox Portable`, no Uninstall entry; an `unins000.cmd`, a Start Menu link, a Run value, a settings folder and a key name it) is the demo for
"Удалить по пути". Read-only probe of the owner's machine for the identity check (nothing is run, version info is read as data; `%VAR%` is expanded):
`UNI_FORCE_PATHS='C:\Program Files\MPV;D:\2Programs' cargo test -p uni-core --test real_system real_system_force_probe -- --ignored --nocapture`.
Demo installer for install tracing: `<root>\installers\sandbox-traced-setup.cmd` (and `sandbox-traced-uninstall.cmd`), written by `sandbox-seed`. It
installs "Sandbox Traced" under `pf\Trace Soft`, adds settings (with a `Cache` folder), a hidden component (`SandboxTracedRuntime`), an App Paths key, a Run value and
vendor values, overwrites four values that exist before it runs (Run `SandboxTraced`, App Paths `shared-tool.exe`, `Shared Soft\Common|Handler`, and Sandbox
Notes' `InstallDir`), and stands in for a background writer (`pfx86\Other Updater`, `Other Soft\Updater|LastCheck`). In sandbox mode the GUI's "Отследить установку"
dialog starts in `installers\` and offers only `.cmd` and `.bat`; `trace::installer_launch` refuses anything else, so a real installer can never run from a sandbox GUI.
`sandbox-clean` refuses unless the folder carries the `.uniinstaller-sandbox` marker.
Debug builds refuse `begin`, `begin_forced`, `run_native`, `apply`, `restore` and `trace::install` for any non-sandbox environment, so `tauri dev` can never uninstall or install a real program.
Viewing the real program list with `npm run tauri dev` (no `UNIINSTALLER_SANDBOX`) is therefore safe, for example to check icons; the update button is not guarded, do not press it. The helper ("Выдать права администратора") is refused in a debug build outside the sandbox (`unavailable`, `debug`) and never elevates there; in sandbox mode it is a non-elevated child (walk below). Never grant rights from an agent on the real system: this machine elevates without a prompt.
An elevated process (only a release build can be one here) works only on the protected store, see `docs/elevation.md`; debug builds never create it.

## The lab (Windows Sandbox, real installers)
Purpose: run real installers and the product's real uninstall, scan, apply and restore flow inside Windows Sandbox and measure the
result with an independent inventory (recall, false deletions, restore, resume after a kill). This is the only place the
`Env::system()` destructive flow ever runs.
- Prerequisites: Windows Sandbox with the `wsb` CLI; .NET SDK 8 (`lab/build.ps1` installs WiX 5 into `target\lab\tools` from nuget.org
  on the first build); NSIS from the Tauri cache (`npm run tauri build` once) or from PATH.
- Run all scenarios: `powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1`. One: add `-Scenario <name>[,<name>]`.
  Re-analyse an old run without a sandbox: `powershell -NoProfile -ExecutionPolicy Bypass -File lab/analyze.ps1 -RunDir target\lab\out\<run>`.
  `-TimeoutMin <n>` caps a scenario (default 20; a guest finishes in about 10 s, so only `-TimeoutMin 0` exercises the timeout path); `-StopStale` stops a Windows Sandbox that is already running (only Windows Sandbox
  processes and `wsb stop` are ever used).
- Runtime: a build takes about 30 s, a sandbox boot plus scenario about 30 s; a full run is a few minutes. Each launch opens a sandbox
  window on the desktop. Agents should run it in the background. `-VGpu` gives the guest the virtual GPU (`<vGPU>Enable</vGPU>` in the `.wsb`); it was added to diagnose WebView2, which does not start in the guest even with it (docs/bugs-lab-scenarios.md), so leave it off.
- The scenarios `own-menu` and `portable` also build the product's own NSIS installer (`lab/build.ps1 -OwnSetup`, passed by `lab.ps1`; `portable` uses the release `uniinstaller.exe`, kept as `uniinstaller-release.exe`, because a debug build never elevates and the location rule of docs/portable.md is reached only by a release build): keyless (`target\lab\tauri-lab.json` sets
  `createUpdaterArtifacts: false`, `TAURI_SIGNING_PRIVATE_KEY*` is removed from the process), a few extra minutes; other scenarios skip it. Outside the lab,
  `npm run tauri build -- --bundles nsis --config target/lab/tauri-lab.json --config src-tauri/tauri.release.json` (after `cargo build --release -p uni-cli`) only checks that `src-tauri/nsis/hooks.nsh` compiles (never run the installer on the host).
- Never run `target/lab/build/*` or `lab/guest/*` on the host: they install, delete and shut down. The only host-side call allowed is
  `target\lab\build\uni-lab.exe check`, which must refuse (exit 2). Real installs, uninstalls, applies and restores happen in the guest only.
- Outputs under `target\lab\out\<run>\`: `_in\` (staged guest input, mapped read-only as `C:\lab`), `<scenario>\` (raw guest output,
  mapped read-write as `C:\out`), `<scenario>.wsb`, `_results\` (`<scenario>.json`, `<scenario>.md`, `summary.md`).
- Delete old runs only with `cmd /c rmdir /s /q <run>`, never with PowerShell `Remove-Item -Recurse`: PowerShell 5.1 can follow reparse
  points the guest created.
- One lab run at a time; `target\lab\lab.lock` enforces it, and a second `lab.ps1` refuses ("another lab.ps1 run is active"). A Windows
  Sandbox that is already running makes `lab.ps1` refuse until it is closed or `-StopStale` is given.
- Lab scripts are ASCII-only and never use two variable names that differ only in case (PowerShell 5.1). Check with
  `grep -rnP '[^\x00-\x7F]' lab/`.
- Verdicts: ERROR (the run is not trustworthy: driver, guest or exit-code problem, nothing measured), FAIL (a product defect: false
  deletion, inconsistent apply report, inexact restore, changed scan, bad resume), RISK (a user-data or control object removed that the
  product offered without a block and the policy `unblocked` ticked), PASS. Recall and precision are reported, not gated. Known gaps
  (Classes, MSI with empty InstallLocation and no component folder found) are listed and never fail a scenario.
- Adding a scenario: `lab/scenarios/<name>.json` with `install` (files in `target\lab\build`, built by `lab/build.ps1`), `after_install`
  (`file`, `delete`, `regval` actions), `target` (the DisplayName), `select` (`default`, `default+reverts`, `default+system` or `unblocked`), optional `lock` (a window program from `lab/apps/lockholder.cs` holds that file, a second copy holds nothing), `close` (after the apply: `uni-lab holders`, then `close-retry`; rule 19 in docs/lab.md), `crash`,
  `expect_begin_error`, `msi` (the begin step must have read a Windows Installer manifest, rule 23), `trace` (the single installer runs under `uni-lab trace`, see below), `before_install` (actions run before the baseline `s0`, for state that
  an install overwrites), and the manifest classes `owned`, `userdoc`, `control`, `gap` and `revert` (values the install overwrote and the product should write
  back; the analyzer maps `revert:<id>` candidates onto their `value:<id>`). Patterns start with `key:` or `value:` for
  registry ids, `service:<name>` (the service's key) or `task:<path>` for services and scheduled tasks, anything else is a path. Tokens: `{PF} {PF86} {CF} {PD} {APPDATA} {LOCALAPPDATA} {DESKTOP} {PUBDESKTOP} {PROGRAMS}
  {COMMONPROGRAMS} {DOCS} {TASKS}`. Matching is case-insensitive, the longest pattern wins, a `key:` pattern covers its subkeys and values.
  Spell `software\\microsoft\\windows\\currentversion` out in full. A RISK or FAIL is a product finding: never edit the manifest or the
  policy to turn it green.

- Hidden scenarios: `hidden-user` (per-user NSIS app with `SystemComponent=1`, expected PASS, 0 false deletions, restore ok) and `shared-suite-hidden`
  (`shared-suite` with the nested plugin hidden, expected PASS with the same Candidates table as `shared-suite`; before the anchor change it was FAIL).
- Forced-removal scenarios (`force-portable`, `force-broken`, `force-msi-bare`, `force-service`, manifest keys `force: { path, name, publisher, run }` and `expect_force`, action `delkey`):
  `force-portable` installs an NSIS app built with `NOARP` (no uninstaller, no Uninstall entry) and removes it by path without running anything (PASS, 7 leftovers found, 0 false
  deletions, restore ok); `force-broken` deletes the Uninstall key after the install and runs the found `uninstall.exe` (PASS, 5 found); `force-msi-bare` expects `listed:installer` and
  `force-service` `refused:service` (rule 16e). A RISK or FAIL is a product finding, never fixed by editing the manifest.
- Trace scenarios (`trace-machine`): the app is installed by `uni-lab trace` between two product snapshots, so the journal and the inventory are compared
  independently (rules 15a-15f and 17 in `docs/lab.md`). Expected: PASS, 3 reverted values, 0 false deletions, `{PF86}\Other Updater` offered at
  Review and not selected, no revert for the unrelated `LastCheck` value. A RISK or FAIL is a product finding, never fixed by editing the manifest.

## Release

Check the [Windows identity](windows-identity.md) before updating the Tauri CLI or changing the package name.
The original installed paths, updater repository, executable and identifier must survive the rename.
Keep the tag in `vX.Y.Z` form. The release title is `Uninstaller X.Y.Z`. The Tauri action expands
`__VERSION__` from the app version after the tag check. Keep all other text in the release notes.

1. Bump `version` in `src-tauri/Cargo.toml`, `crates/cli/Cargo.toml` (a literal: `uni.exe` is shipped with the app and the test `version_is_the_windows` fails when they differ), `tauri.conf.json`, `package.json` and `package-lock.json`; write the Russian release text into
   `.github/release-notes.md` for the release page and update offer, then commit. After the release build, check that neither shipped exe names `vcruntime140.dll` (the CLI gets it through `crates/cli/build.rs`).
2. Push `main` first and wait for the `ci` workflow (`gh run watch`): it runs the tests on a GitHub runner, whose environment differs from this
   machine (an 8.3 `TEMP`, docs/bugs-operations.md). Only when it passes: `git tag vX.Y.Z && git push origin vX.Y.Z`. A tag pushed with a
   failing commit cannot be moved (published history); the fix ships as the next patch version, as 0.4.0 did as 0.4.1.
3. The tag starts `.github/workflows/release.yml`. It runs `cargo audit`, verifies Windows CI or repeats the full Rust suite, builds `uni.exe` (`cargo build --release -p uni-cli`), builds a signed NSIS installer that carries it
   (`src-tauri/tauri.release.json` adds the resource; `uni.exe` lands next to `uniinstaller.exe`) and publishes the release plus `latest.json`. The app checks `releases/latest/download/latest.json`. A known vulnerability in `Cargo.lock`
   fails the release. After the installer the same workflow builds `Uninstaller_<v>_x64_portable.zip` (`uniinstaller.exe`, `uni.exe` and an empty `portable`), fails unless the archive holds exactly those three entries and `portable` is empty, attaches it with `gh release upload` and appends its SHA-256 to the release text (docs/portable.md; the page has no zip for a moment because the release is public first; this step cannot be run locally). Run `cargo audit` locally before tagging (`cargo install cargo-audit --locked` once) and fix it with a precise
   `cargo update -p <crate>`. Warnings (unmaintained, unsound, yanked) do not fail it.
4. Local signed build check (never run the release exe against the real system for testing):
```bash
TAURI_SIGNING_PRIVATE_KEY="$(cat "$HOME/.tauri/uniinstaller.key")" \
TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat "$HOME/.tauri/uniinstaller.key.password")" \
npm run tauri build -- --config src-tauri/tauri.release.json     # after cargo build --release -p uni-cli; target/release/bundle/nsis/Uninstaller_<v>_x64-setup.exe and .sig
```

### Checking downloaded release packages

After publishing and verifying the signed update, run the [package check](lab.md#published-packages) with `-ReleaseTag vX.Y.Z`.
The guest checks versions and visible windows using the actual installer and ZIP in one session. It does not rebuild the GUI or repeat the Rust test suite.

### Reusing Windows CI on a tag

Every branch push runs `cargo test --workspace --locked --no-fail-fast`. After the tests pass on `main`, CI uploads a one-day Actions artifact containing only a digest. Its name binds the repository, commit, run, attempt, test command, Windows image, Rust and Cargo versions and relevant build and test environment settings. The tagged build computes the same digest on its own runner.

`.github/scripts/windows_ci.py` uses read-only [workflow run](https://docs.github.com/en/rest/actions/workflow-runs), [job](https://docs.github.com/en/rest/actions/workflow-jobs) and [artifact](https://docs.github.com/en/rest/actions/artifacts) metadata. Only a successful `ci.yml` push to `main` at the exact tagged SHA counts. The current attempt must have passed the stable toolchain and full test steps on `windows-latest`. The script checks the artifact name and expiry and rechecks the attempt before confirming. It never downloads CI binaries.

Missing, expired, ambiguous or mismatched evidence, a rerun in progress or an API error all leave the full test step enabled. The pre-tag CI requirement, sandbox checks, audit, version check, signed installer and portable ZIP checks still apply. Run `python -B .github/scripts/test_windows_ci.py` to test both decisions offline.

### Key management
- Key pair: `~/.tauri/uniinstaller.key` and `.key.password` (outside the repo, ignored by `.gitignore`); the public key is in `tauri.conf.json`.
- GitHub secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` were set with `gh secret set ... < file`.
- The password file sits next to the key, so at rest the key is protected only by the Windows account.
- During `tauri build`, locally and in CI, the key and password are in the environment of every dependency's build script.
- Rotating the key: generate a new pair, put the new pubkey into `tauri.conf.json`, reset both secrets. Installed versions signed with
  the old key cannot auto-update and must be reinstalled manually.

Moved out (2026-12-07): screenshots, the UI harness and the UI style are in docs/ui.md; the manual checks are in docs/manual-checks.md and docs/manual-checks-sandbox.md.

## The signature worker's profile (roadmap 6b)
`cargo test -p uni-core --test sig` (and any test that checks a signature with the default `WorkerCmd`) creates the per-user AppContainer profile `Uniinstaller.SigWorker` on the machine that runs it (registry keys under `HKCU\...\AppContainer` and `%LOCALAPPDATA%\Packages\uniinstaller.sigworker`). Remove it with `cargo test -p uni-core --test sig remove_the_profile -- --ignored` or `uniinstaller.exe --remove-sig-container`. `docs/measure/container-state.ps1` lists what a profile adds (read-only). See docs/signatures.md.
