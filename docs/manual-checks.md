# Manual checks (not automated)

Checks only a person can do on the real machine (an agent never elevates here). Split out of docs/development.md on 2026-12-07.

- Elevation (owner only, release build; this machine elevates WITHOUT a UAC prompt, so an agent never does this): the checklist is in `docs/elevation.md` (grant rights and watch the helper process, `icacls C:\ProgramData\uniinstaller` and `<SID>`, the popover's protected folder, the OneDrive operation's strip, another account, close the app). Before the helper, "Перезапустить от имени администратора" was verified on
  2026-11-18 with release 0.1.1 on the owner's machine: from the 7-Zip card the app restarted elevated (title pill, warning strip gone,
  token elevated). The owner has to click and confirm UAC; Windows Sandbox runs with UAC off and cannot test it.
- Launch the installed app from the Start menu, never from an agent shell (see `docs/bugs-ui.md`, black window).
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
  Sandbox Notes' `resources` (Listed inside, no open button), `pf` and the sandbox root (refused). Verified on 2026-11-19, see `docs/bugs-ui.md`. UI Automation names of buttons with an icon glyph start with the glyph: match by suffix.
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
  the run may end with a launch error; record the observed behaviour in `docs/bugs-ui.md`.

- Window state (`tauri-plugin-window-state` 2.4.1, size, position and maximized only, Rust side, no capability needed; state in `%APPDATA%\io.github.takeshilp.uniinstaller\.window-state.json`, written at close): verified 2026-12-04 in `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set and Win32 calls on the window only (moved and resized to 210,130 1010x710, closed with WM_CLOSE, started again: the same rectangle; maximized, closed, started again: zoomed). The file was deleted afterwards, the sandbox cleaned. 2.5.x of the plugin pulls a newer `wry`, so the version stays on 2.4.1 until Tauri itself is updated.

- Mica (Windows 11): `transparent: true` in `tauri.conf.json`, `set_effects(Mica)` in the setup of `main.rs`; the result is `appInfo.backdrop`. The page lets its window colour show through (`html.mica`, `--bg: transparent`) only when the core reported success, Windows' transparency is on, no contrast theme is active and the app theme equals the system theme; otherwise it stays solid. Verified 2026-12-04 on Windows 11 (build 26300) in `npm run tauri dev` started through WMI (see `docs/bugs-ui.md`, black window) with `UNIINSTALLER_SANDBOX` set: the list renders over a tinted Mica, no black or see-through window. Not verified: "Transparency effects" switched off, Windows 10 (the failure path), a light system theme.
- Registry recall (owner, after merging `claude/registry-recall`; nothing destructive by an agent): on a program that is still installed, open its preview and confirm that no protocol, extension, usage-trace or Microsoft key is offered while its files exist. After a real uninstall of a throwaway program, confirm the whole protocol key, the ProgID and extension keys, the MuiCache, Compatibility Assistant and UserAssist values are listed unticked, remove them, then restore the operation and compare `reg export` of the keys before and after. For OneDrive, PowerToys or Teams, check that `Software\Microsoft\<name>` is offered only after the program is uninstalled and no other entry of the same product is installed. The "search again" button on a finished operation lists what appeared after the uninstall.
