# Development

## Prerequisites
Windows 11, Rust (stable, 1.90+; edition 2024), Node 24 with npm, Visual Studio 2022 Build Tools, Git, `gh` for releases.
Cargo lives in `%USERPROFILE%\.cargo\bin` and is not on PATH by default:
- Git Bash: `export PATH="$HOME/.cargo/bin:$PATH"`
- PowerShell: `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`

Environment variables do not survive between separate shell calls; set what a command needs in the same call.

## Build, test, run
```bash
npm install                                   # only @tauri-apps/cli
cargo test --workspace                        # fixtures only: temp dirs and HKCU\Software\uniinstaller-tests\<tag>
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p uni-core --test real_system -- --ignored --nocapture   # read-only, real machine
cargo test -p uni-core --test real_system real_system_snapshot_cost -- --ignored --nocapture   # install-trace snapshot cost: objects, ms, memory
cargo test -p uni-core --test real_system real_system_icons -- --ignored --nocapture   # icon of every program: icons, letters, ms
cargo test -p uni-core --test real_system real_system_lock_holders -- --ignored --nocapture   # Restart Manager, read-only: who holds NTUSER.DAT (ms, holders, reasons); UNI_LOCK_PATHS=<a;b> adds files of your choice. Never closes anything
cargo test -p uni-core --test real_system real_system_services_tasks -- --ignored --nocapture   # services and tasks: counts, ms, every candidate (read-only; run it elevated to see the admin-only keys)
cargo test --release -p uni-core --test real_system real_system_msi_counts -- --ignored --nocapture   # Windows Installer manifests: what they would add, counts and ms only (UNI_PREVIEW_HIDDEN=1 adds hidden entries)
cargo test --release -p uni-core --test real_system real_system_references -- --ignored --nocapture   # references into program folders: counts and ms only
cargo test -p uni-core --test real_system real_system_who -- --ignored --nocapture   # who references this file (docs/who-references.md): counts and ms only, read-only
npm run tauri dev                             # GUI; always through npm, plain `cargo run` gives a blank window
cargo run -p uni-cli -- list                  # read-only CLI on the real machine; `list --hidden` adds the SystemComponent entries
# dry run of every program to a file (diff two dumps to see what a rule change does to real data; UNI_PREVIEW_HIDDEN=1 adds hidden entries):
UNI_PREVIEW_DUMP=<absolute file> cargo test -p uni-core --test real_system real_system_preview_dump -- --ignored --nocapture
# timing of every dry run and of the walks of the Program Files child folders (counts, ms and a walk digest only; compare runs taken back to back):
cargo test --release -p uni-core --test real_system real_system_preview_timing -- --ignored --nocapture
```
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
  window on the desktop. Agents should run it in the background.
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
  (Classes, the emptied task folder, MSI with empty InstallLocation and no component folder found) are listed and never fail a scenario.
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

## Screenshots
Keep the script outside the repo. Capture only the app window: find it by title, `SetProcessDPIAware`, then `PrintWindow(hwnd, hdc, 2)` into a bitmap (it
renders the window itself, so windows on top of it do not leak into the image; `CopyFromScreen` of the window rect does include them).
Driving the sandbox GUI without touching the mouse: UI Automation (`System.Windows.Automation`) reaches the app window; buttons and checkboxes answer
`InvokePattern` and `TogglePattern` by name; the native file dialog is a child `#32770` whose list items answer `InvokePattern` (the file-name field does
not). The expandable group headers are plain `div`s without a pattern: post `WM_MOUSEMOVE`, `WM_LBUTTONDOWN` and `WM_LBUTTONUP` (or `WM_MOUSEWHEEL`) to
the `Chrome_RenderWidgetHostHWND` child with `PostMessage` (client coordinates of the screenshot).
Real-system screenshots: list, card, confirmation modal (opened and cancelled) and preview only.
Design checks of the UI (outside the repo, kept by the owner of the work): a headless-Edge harness with a mocked Tauri IPC renders any screen from `ui/` by name (`?shot=<name>&theme=dark|light`), in five sets: dark and light at 1280x860, forced colors (`--force-high-contrast`), narrow 900x620 (the window minimum) and wide 1920x1080. Three self-test shots (`focussb`, `keyssb`, `reskeyssb` for the result screen of per-item restore, with the mocks `rsel0 rsel1 rsel2 rlinks rmixed rintr rpurgeintr rbusy rhist`) press keys and print PASS/FAIL lines for focus, dialogs, the keyboard model, the menus, batch order and Mica; run them after any change of `render()`, `set()` or the keyboard block. Mica is not drawn by `PrintWindow`: capture it with `CopyFromScreen` of the window rect while the window is topmost, and discard the image if anything else shows at its edges.

## Release
1. Bump `version` in `src-tauri/Cargo.toml` (and `tauri.conf.json`), commit.
2. `git tag vX.Y.Z && git push origin vX.Y.Z`. `.github/workflows/release.yml` runs `cargo audit` and the tests, builds a signed NSIS installer
   and publishes the release plus `latest.json`. The app checks `releases/latest/download/latest.json`. A known vulnerability in `Cargo.lock`
   fails the release: run `cargo audit` locally before tagging (`cargo install cargo-audit --locked` once) and fix it with a precise
   `cargo update -p <crate>`. Warnings (unmaintained, unsound, yanked) do not fail it.
3. Local signed build check (never run the release exe against the real system for testing):
```bash
TAURI_SIGNING_PRIVATE_KEY="$(cat "$HOME/.tauri/uniinstaller.key")" \
TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat "$HOME/.tauri/uniinstaller.key.password")" \
npm run tauri build     # target/release/bundle/nsis/Uniinstaller_<v>_x64-setup.exe and .sig
```

### Key management
- Key pair: `~/.tauri/uniinstaller.key` and `.key.password` (outside the repo, ignored by `.gitignore`); the public key is in `tauri.conf.json`.
- GitHub secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` were set with `gh secret set ... < file`.
- The password file sits next to the key, so at rest the key is protected only by the Windows account.
- During `tauri build`, locally and in CI, the key and password are in the environment of every dependency's build script.
- Rotating the key: generate a new pair, put the new pubkey into `tauri.conf.json`, reset both secrets. Installed versions signed with
  the old key cannot auto-update and must be reinstalled manually.

## Manual checks (not automated)
- Elevation (owner only, release build; this machine elevates WITHOUT a UAC prompt, so an agent never does this): the checklist is in `docs/elevation.md` (grant rights and watch the helper process, `icacls C:\ProgramData\uniinstaller` and `<SID>`, the popover's protected folder, the OneDrive operation's strip, another account, close the app). Before the helper, "Перезапустить от имени администратора" was verified on
  2026-11-18 with release 0.1.1 on the owner's machine: from the 7-Zip card the app restarted elevated (title pill, warning strip gone,
  token elevated). The owner has to click and confirm UAC; Windows Sandbox runs with UAC off and cannot test it.
- Launch the installed app from the Start menu, never from an agent shell (see `docs/bugs.md`, black window).
- Updater: verified end to end on 2026-11-18 in Windows Sandbox with networking on: published 0.1.0 installed silently (`/S`),
  the banner offered 0.1.1 about 6 s after start, the update button (pressed through UI Automation) downloaded, verified and
  installed 0.1.1 in about 5 s. Repeat at a release that changes the updater config, the signing key or the NSIS install mode.
- Install tracing in the GUI (sandbox only; the title bar must show the ПЕСОЧНИЦА pill): `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set, then
  "Отследить установку" -> choose `installers\sandbox-traced-setup.cmd` -> Начать -> Готово -> Открыть программу (card shows the journal strip) -> Предпросмотр
  остатков (strip, the "Прежние значения" group, a blocked row for Sandbox Notes' `InstallDir`) -> Запустить деинсталлятор -> tick "Прежние значения" ->
  Удалить выбранное (confirmation for 3 values) -> Восстановить всё. Verified on 2026-11-18: 26 created objects and 5 modified values, 3 values returned, the Run
  value exactly as the installer left it after the restore. Never pick a real installer, even in sandbox mode (the core refuses anyway).
- Hidden programs in the GUI (sandbox only, ПЕСОЧНИЦА pill): hide Notes with the `reg add` lines above, then: Notes is absent; tick "Показать скрытые" and Notes and
  "Sandbox System Component" appear with the "СКРЫТАЯ" pill; the Notes card shows the warning strip; "Запустить деинсталлятор" opens the dialog with the run
  button disabled; tick the confirmation and it is enabled; run, review, "Удалить выбранное", "Восстановить всё". Verified on 2026-11-19 with UI Automation: all of the above, Run disabled until the box is ticked; the restore returned everything.
- Forced removal in the GUI (sandbox only, ПЕСОЧНИЦА pill): "Удалить по пути" -> "Выбрать программу…" -> the native dialog (drive it with UI Automation: it is a child `Window` of the app
  window; the file-name box is a `ComboBoxEx32` > `Edit` with automation id 1148 (1152 in the folder dialog) that answers `WM_SETTEXT` but not `ValuePattern`, and "Открыть" answers
  `BM_CLICK`) -> `...\Local\Programs\Sandbox Portable\portable.exe`. The confirm screen suggests "portable" (no version info), shows `unins000.cmd` unselected and the run button
  disabled until it or "Не запускать" is chosen; run, review (forced strip, nothing ticked), tick the groups (Weak rows need their own tick), "Удалить выбранное", the result
  with the ПРИНУДИТЕЛЬНО pill, "Восстановить всё". Also: the folder dialog on the same folder, `pf\Sandbox Soft\Shared Tool` (Listed folder, "Открыть программу" opens its card),
  Sandbox Notes' `resources` (Listed inside, no open button), `pf` and the sandbox root (refused). Verified on 2026-11-19, see `docs/bugs.md`. UI Automation names of buttons with an icon glyph start with the glyph: match by suffix.
- Deleting an operation's backup in the GUI (sandbox only, ПЕСОЧНИЦА pill; docs/backups.md): Sandbox Notes -> uninstall -> "Удалить выбранное" -> the result bar shows "Удалить резервную копию" ->
  the dialog (size, "Отменить удаление копии нельзя", Cancel focused; Escape cancels) -> confirm: the info strip, no restore button, History row "копия удалена", `<root>\data\operations\<op>\q` gone and
  `manifest.json` still there. The unfinished state: before confirming, hold a payload (`[IO.File]::Open(<q>\3_Sandbox_Notes.lnk,'Open','Read','Read')` from a PowerShell you started; kill it afterwards): the
  Russian error banner, the warning strip with "Открыть папку", "Завершить удаление копии", no "Восстановить всё". A fully restored operation (Sandbox Suite) shows no purge button. Verified on 2026-12-03 with
  UI Automation and window screenshots; the purge through the helper was not walked in the GUI (docs/backups.md).
- Program icons (read-only, real list in `npm run tauri dev` without `UNIINSTALLER_SANDBOX`; sandbox mode shows letters only): verified on 2026-11-19 with UI Automation and window screenshots: 94 visible programs
  (75 with an icon), 282 with the hidden ones (103); hidden entries without DisplayIcon keep the letter, the 7-Zip card shows the 48 px icon, Discord and rustup keep the letter (no icon resources).
- Services and tasks in the GUI (sandbox only, ПЕСОЧНИЦА pill): `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set, Sandbox Notes -> "Предпросмотр остатков" (the group "Службы и задачи"
  with the stand-in service and task, unticked, 65 Review) -> "Запустить деинсталлятор" (80 Safe once the exe is gone) -> tick the group -> "Удалить выбранное" (the confirmation "Остановить и удалить службы и задачи: 2?")
  -> the result group -> "Восстановить всё" (the info strip that recreated services are not started). Verified on 2026-11-19 with UI Automation and window screenshots. The real-system preview of Yandex Telemost
  (read-only) shows the same group with the real service (running) and task, and the warning strip with the administrator restart button when not elevated.
- Locked files in the GUI (sandbox only, ПЕСОЧНИЦА pill): `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set in the same shell call, and compile the holder once
  (`New-Item -ItemType Directory -Force target\manual; powershell -NoProfile -Command "Add-Type -Path lab\apps\lockholder.cs -OutputAssembly target\manual\lockholder.exe -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms"`).
  Start `Start-Process target\manual\lockholder.exe -ArgumentList '"<sandbox>\users\me\AppData\Local\Programs\Sandbox Notes\config.ini"','"<sandbox>\ready.txt"','900'` (the only program you may let the app close; it ends by
  itself after 900 s). Sandbox Notes -> Запустить деинсталлятор -> tick "Файлы программы" -> Удалить выбранное: the row shows ЗАНЯТО and "Держит: lockholder.exe (PID n, окно)", the strip has
  "Закрыть эти программы и повторить". **If the modal lists anything other than the holder you started, press Отмена and stop**: `UNIINSTALLER_SANDBOX` sandboxes files and the registry, not processes.
  Confirm: УБРАНО, the holder has exited, the strip "Закрыто: lockholder.exe." shows. Second walk (new `sandbox-seed`, the native uninstaller deletes the Uninstall key, so a restored Notes is not startable again): hold `config.ini` with a PowerShell
  console (`Start-Process powershell -WindowStyle Hidden -ArgumentList '-NoProfile','-Command',<a quoted command that runs `$f=[IO.File]::Open('<config.ini>','Open','Read','None'); Start-Sleep 600`>`) -> the row says
  "Держит: Windows PowerShell 5.1 (PID n, консоль) — консольная программа: закройте её окно сами", there is no close button. Press "Повторить после перезагрузки": the strip and the ПЕРЕЗАГРУЗКА pill in История;
  stop your holder, set `"continueAfterReboot"` in that op's `manifest.json` to `1` (edit it as UTF-8: `Get-Content` without `-Encoding UTF8` re-encodes the Russian OS error text), restart the GUI: the banner "Компьютер перезагружен: можно
  продолжить удаление «Sandbox Notes»." with Продолжить, Позже, Не напоминать; Продолжить opens the result ("Сейчас этот объект никто не держит"), Повторить removes the file and clears the marker. Verified on 2026-11-19 with UI
  Automation and window screenshots (PrintWindow of the app window only). Stop the holders you started, close the app, `sandbox-clean`.
- The helper in the GUI (sandbox only, ПЕСОЧНИЦА pill): `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set in the same shell call, popover -> "Выдать права администратора" (a non-elevated child `uniinstaller.exe --helper ... --sandbox <root>` appears; the row says "выданы"), Sandbox Notes -> uninstall -> review -> "Сканировать снова" -> "Удалить выбранное" -> "Восстановить всё": the manifest is in `<root>\pstore\operations`, not in `<root>\data`, and History shows "АДМИНИСТРАТОР". Kill the helper process and start another operation: the error says the connection was lost and the row "связь потеряна"; "Выдать права" connects again. "Вернуть обычные права" ends the helper process. Without `UNIINSTALLER_SANDBOX` (real list, read-only) the row says that rights are granted only in sandbox mode and there is no button. Verified 2026-11-25 with UI Automation and window screenshots (PrintWindow).
- Batch uninstall in the GUI (sandbox only, ПЕСОЧНИЦА pill): see "Manual walk" in `docs/batch.md`.
- Other users' leftovers in the GUI (sandbox only, ПЕСОЧНИЦА pill; re-seed first, the seed gained bob and carol): see "GUI" in `docs/profiles.md`.
- References card in the GUI (sandbox only, ПЕСОЧНИЦА pill): see "Manual walk" in `docs/references.md`.
- "Кто ссылается на файл" in the GUI (sandbox only, ПЕСОЧНИЦА pill): see "Manual walk" in `docs/who-references.md`.
- Running screen with a slow uninstaller and "Не ждать дальше".
- Mark-of-the-Web on an installer (NOT run by the agent: it can pop a security dialog on the desktop). In the sandbox GUI: write
  `Set-Content -LiteralPath "<sandbox>\installers\sandbox-traced-setup.cmd" -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"`, trace the
  installer again and note whether a security prompt appears, whether the run fails or waits, and what the result screen shows; then
  `Remove-Item -LiteralPath <that file> -Stream Zone.Identifier`. `ShellExecuteExW` runs with `SEE_MASK_FLAG_NO_UI`, so a prompt may be suppressed and
  the run may end with a launch error; record the observed behaviour in `docs/bugs.md`.

- Window state (`tauri-plugin-window-state` 2.4.1, size, position and maximized only, Rust side, no capability needed; state in `%APPDATA%\io.github.takeshilp.uniinstaller\.window-state.json`, written at close): verified 2026-12-04 in `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set and Win32 calls on the window only (moved and resized to 210,130 1010x710, closed with WM_CLOSE, started again: the same rectangle; maximized, closed, started again: zoomed). The file was deleted afterwards, the sandbox cleaned. 2.5.x of the plugin pulls a newer `wry`, so the version stays on 2.4.1 until Tauri itself is updated.

- Mica (Windows 11): `transparent: true` in `tauri.conf.json`, `set_effects(Mica)` in the setup of `main.rs`; the result is `appInfo.backdrop`. The page lets its window colour show through (`html.mica`, `--bg: transparent`) only when the core reported success, Windows' transparency is on, no contrast theme is active and the app theme equals the system theme; otherwise it stays solid. Verified 2026-12-04 on Windows 11 (build 26300) in `npm run tauri dev` started through WMI (see `docs/bugs.md`, black window) with `UNIINSTALLER_SANDBOX` set: the list renders over a tinted Mica, no black or see-through window. Not verified: "Transparency effects" switched off, Windows 10 (the failure path), a light system theme.

## UI style
Plain CSS in `ui/styles.css`, tokens in `:root` (dark, the default) and `html[data-theme=light]`. `app.js` sets `data-theme` from the stored choice (`localStorage`
key `uni-theme`: `light` or `dark`; absent means follow Windows, live through `matchMedia`). Never write a colour outside the tokens.
- **Surfaces:** `--bg` window, `--surface` cards, `--surface2` raised layers (dialogs, popover, toast) and secondary buttons. Layers are separated by a 1 px
  `--stroke`, not by shadow; `--shadow` only on raised layers. Radii: `--r-sm` 4 px (buttons, inputs, checkboxes, pills), `--r-md` 8 px (cards, dialogs, tiles),
  `--r-full` only for the round "done" mark.
- **Accent:** the Windows accent colour (CSS system colour `AccentColor`), set by `applyAccent()` only when it keeps 3:1 against `--bg-base` and `--surface` and
  a text colour reaches 4.5:1 on it (white first, then near black); otherwise the stylesheet's green stays. Not applied in forced colors (system colours rule there).
- **Meaning:** success green, info blue, warn amber, danger red; a strip has a 3 px coloured left edge and an icon (CSS `::before`), so colour is never the only cue.
  Accent colour is for actions and selection only, never for status.
- **Type:** four text sizes (12, 14, 20, 28 px: `--fs-*`) and two weights (400, 600); Segoe UI Variable Text up to 14 px, Display from 20 px; icon glyph sizes are separate.
  Sizes in columns use `tabular-nums`. Spacing is a multiple of 4.
- **Motion:** functional only, 83 ms fades (`--t-fast`), no press scale, no shimmer. A wait longer than 200 ms shows an indeterminate bar with what is loading
  (`loadingBlock`, the delay is CSS). Under `prefers-reduced-motion` the fades stay, movement stops.
- **Waiting and next steps:** every wait names the program (`Ждём деинсталлятор «…»`, `Ищем остатки «…»`); a step the core does alone (apply, restore, retry) is the screen `working` (`runOp(cmd, args, kind)`: title, program and item count, an indeterminate bar, no Back; an error returns to the previous screen). After an uninstaller that did not start or did not remove the program, the outcome offers the next steps (removal by path with the install folder as a hint, leftover preview, back to the list); the exit code is shown only when it is not 0.
- **Errors and numbers:** no English text of the core or Windows reaches the user. `humanError` (one place, `app.js`) maps fixed core texts (`S.errors`, `S.statusDetail`), OS errors by their number (`(os error N)`, `S.osErrors`; the number is the same on every Windows language) and any other English text to one generic sentence; the raw text stays behind a "Подробнее" disclosure (`moreBlock`, `strip(kind, text, btn, raw)`). Text that already has Cyrillic (a localized Windows message) is shown as it is. Dates `yyyymmdd` of the card are long dates; counts and sizes go through `Intl.NumberFormat('ru-RU')` (`N()` in `strings.js`, `nf` in `app.js`). The who-references field error is tied to the input (`aria-invalid`, `aria-describedby`), and one button ("Найти ссылки", "Проверить снова" after a result) runs the search.
- **Copy and density:** a strip is one sentence; the rest is a pair `[sentence, detail]` in `strings.js` and sits behind "Подробнее" (`strip(kind, text, btn, raw)`; the strips of the plan went from 666 to 243 visible words). Technical rows of the card (id, registry entries, commands) are behind "Технические сведения"; no score or registry hive is shown in plain lines (the points stay in the row tooltip). Dialog buttons say verb and object ("Удалить службы и задачи", "Вернуть значения"). Banners stack (at most 3, each with its own dismiss, actions never wrap). The list toolbar is one row: search, "Показать скрытые", "Выбрать несколько" and a menu "Ещё" (who references, removal by path, trace; `role=menu`, arrows, Esc returns to the button). Rows are 46 px; at a window height up to 760 px the subtitles hide (`.hideshort`), so 900x620 shows 8 programs or 3 review groups.
- **Review and result:** the review header is the selected size ("к удалению") with "из N найденного" muted; a preview has no checkboxes (rows are the Tab stops, Enter shows the file) and its primary action is "Запустить деинсталлятор" (confirmation on the card), export only in the header. A row shows all its evidence and the block reason as text (no hover needed). The result bar has one primary ("Готово"), "Восстановить всё" as the visible undo, and a menu "Ещё" (export, delete the backup in `danger`); `.btn.danger` is solid red with `--on-danger`, the purge dialog uses it. A per-item restore (roadmap) goes into the `.rowend` slot of a result row.
- **Settings popover:** a `role=dialog` (focus moves in, Tab stays inside, Esc returns to the gear). Rows: version, one "Права администратора" row (state and its button; "есть" when the program itself is elevated), data folder with a labelled "Открыть папку" button (long paths break after a backslash via `pathWbr`, never one letter per line at 360 px), the theme group (radios: Как в Windows, Светлая, Тёмная; applied live and stored in `uni-theme`, "Как в Windows" clears it), the "Клавиши" disclosure (the table `S.keys`, kept open over redraws) and the update check.
- **Batch order:** while picking, a ticked row shows its number (the tick order); on the confirmation screen the rows are one Tab stop with up/down buttons and Alt+Up/Down. The core accepts only the exact shown order (`batch::confirmed`), so a move calls `batch_prepare` again with the new order and the screen shows what it returned (no Rust change).
- **Mica:** `html.mica` makes only `--bg` transparent; cards, dialogs and the popover keep opaque surfaces, so their contrast numbers hold. Text directly on the window colour has no measured number (see `docs/shortcuts.md`).
- **Forced colors** (Windows contrast themes): the last block of `styles.css` maps every token to a system colour, so meaning rests on borders, icons and shape: strips keep their
  icon and a thick edge (danger thicker), pills and badges get a border, the selected tab and the primary button are `Highlight` with `HighlightText`, checkboxes are native.
  Chromium paints a Canvas plate behind text on a non-Canvas system colour, which hides `HighlightText`: those two elements use `forced-color-adjust: none` with their own pair.
  Check with the harness flag `--force-high-contrast` (see Screenshots), never by guessing.
- **Redraw and focus:** `set()` redraws `#main` and `#bar` completely, so never keep a node across it. `render()` remembers the focused control by id or `data-*` attributes
  (and the caret of a text field) and refocuses it; after a change of screen the focus goes to the new `h1`. The popover, dialog, toast and banner go through `setHtml`, which
  skips markup that did not change (focus, scroll and a running fade survive). Every confirmation uses `dialogHtml` (focus on Cancel, the page behind is `inert`, Tab wraps,
  Escape closes, focus returns to the control that opened it). A group of the review is `h3 > button[aria-expanded]` with its checkbox beside it, not inside it.
  Status for screen readers goes through `announce()` (polite `#live`, assertive `#alert`); a toast is announced, stays while hovered or focused, and has a close button.
  The harness self-test `?shot=focussb` (outside the repo) checks these rules.
- **Keyboard:** a list is one Tab stop (roving tabindex, `data-rove` holds the item selector, `data-before` the field above): the program list (`#list`), the history
  (`#hlist`) and the review (`#revlist`: group checkbox, group button, row checkbox). The shortcuts live in one place, the block "keyboard" of `app.js`, and are
  listed to the user in `S.keys` (the settings popover): Ctrl+F or any letter (search on the list and the history), arrows, Home, End, PgUp, PgDn, Enter (open; on a
  review row show the file), Space (tick), Right and Left (open and close a review group), Ctrl+A (tick a group), Delete (uninstall confirmation for the focused
  program), Esc (dialog, popover, search text, selection mode, then back), Alt+Left (back), Alt+Up and Alt+Down (move a program in the batch queue on the confirmation screen), F5 (reload list or history; the page itself never reloads). Screens that wait
  for something or hold a running step (loading, running, a trace between snapshots, the forced check, a running batch) do not go back by key.
  The list order (name, size, install date; a second press reverses it; missing values last) is stored in `localStorage` key `uni-sort`.
- **Cursor:** the arrow for buttons, the hand only for `.link`.
- **Focus:** `:focus-visible` only, a 2 px `--focus` ring plus a 1 px ring in the window colour; never removed.
- Status texts are stored in capitals in `strings.js` and shown as sentences by CSS.
- **Contrast (measured with the harness script, WCAG ratios; text needs 4.5, control borders and UI 3):** dark: text/bg 15.5, muted/surface 5.9, muted/surface2 5.3,
  faint/surface2 4.8, on-accent/accent (green) 11.6, `--stroke-strong`/surface 4.4 and /surface2 3.9, success/info/warn/danger text on surface 8.9/7.2/9.0/5.5, and on
  their tints 6.8/5.7/6.8/4.5 (lowest). Light: text/bg 15.5, muted/surface 6.6, muted/bg 6.0, faint/bg 5.1, on-accent/accent (green) 6.3, `--stroke-strong`/bg 4.6,
  success/info/warn/danger on surface 6.3/6.1/5.9/6.6 and on their tints over bg 5.0/4.8/4.7/5.1 (lowest). `--stroke` is decorative (1.3 to 1.5 against its surface).
