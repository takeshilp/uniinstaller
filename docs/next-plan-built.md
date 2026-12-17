# Next plan: releases 0.5 to 0.7 as planned (all built)

The items of releases 0.5, 0.6 and 0.7 as they were planned, all built (split from `docs/next-plan.md` on 2026-12-16, which was past 41 KB). The housekeeping, the recall gaps, releases 0.8 to 1.0 and the owner decisions are in `docs/next-plan.md`; what was built and when is in `docs/roadmap.md`.

## Release 0.5: quick wins and safety nets
### 3m Export the program list (S)
- "Ещё" menu on the list: "Экспорт списка" → save dialog, CSV (UTF-8 with BOM for Excel) or HTML (one self-contained file, escaped).
- Columns: name, publisher, version, source (program, Store, hidden), install date, size, install folder.
- `uni list --csv` in the CLI.
- **Risks:** none beyond escaping (CSV formula injection: prefix `=+-@` cells with `'`).
- **Tests:** escaping, BOM, hidden entries only when shown.
- **Done 2026-12-09.** Two items in the list's "Ещё" menu, "Экспорт списка (CSV)" and "(HTML)": the page builds the text from what the list
  shows (filter, search, hidden entries only when shown), so the column names stay in `ui/strings.js`; `ops::export_list` writes
  `reports\programs-<ms>.csv|html` (CSV with a UTF-8 BOM) and the toast offers the folder, like every other export (there is no save dialog in
  the app). CSV uses `;`, the separator Excel expects with Russian regional settings; every cell is quoted, a cell that starts with
  `= + - @`, tab or CR gets a leading apostrophe. `uni list --csv` prints the same columns with English headers. Tests: `export_list_writes_into_reports`
  (core), `csv_quotes_and_guards_formulas` (CLI), harness self-test `exportsb` (10 checks; with the formula guard removed two of them fail).

### 4 Backups: switch, period, totals (M)
- Settings popover gets "Резервные копии":
  - automatic deletion on/off;
  - period 30, 90, 180 or 365 days;
  - the total size, with "Открыть в Истории".
- Stored per store in a small settings file written through `store_guard` (protected store: helper request). Older builds ignore it.
- History: the total backup size on top; operations older than the period are marked "скоро удалится" before retention runs.
- **Risks:** storedFormat (new settings file), dataLoss (a shorter period deletes sooner: confirm when shortening; never shorter than 7 days).
- **Tests:**
  - the period is respected;
  - "off" means nothing is deleted;
  - shortening asks first;
  - protected-store write goes through the helper.
- **Lab:** none, retention is covered by tests; one `force-portable` run if the purge path changes.
- **Done 2026-12-09** (docs/backups.md "Settings file"): `settings.json` per store (`crates/core/src/settings.rs`); the two stores merge
  monotonically (the safer value wins: off, then the longer period; a corrupt file reads as off), so a write can only make a store's own
  file less safe with `confirmed`; floor 7 days, menu 30/90/180/365; the helper request `SetBackupSettings`; the settings popover group
  with Save and a confirmation that counts what the next run removes; History marks "скоро удалится". No lab run (the purge path is
  unchanged). Tests: 519 pass; harness self-test `bkupsb` (31 checks).

### 3h Restore point before an uninstall (M)
- Optional checkbox on the uninstall confirmation, "Создать точку восстановления Windows" (default off; remembered).
- `SRSetRestorePoint` (BEGIN_SYSTEM_CHANGE / END) through the helper (needs admin); without rights the box shows "нужны права".
- Honest about Windows rules:
  - System Protection off on the system drive → "защита системы выключена";
  - Windows skips a point within 24 h of the last one unless `SystemRestorePointCreationFrequency` is set, which we do not change;
  - show what Windows answered.
- Recorded in the operation (`restore_point: {seq, created_ms}`) and shown on the result: "откатить можно в «Восстановлении системы»"
  (we never roll back a restore point ourselves).
- **Risks:** security (new helper request, id-only), storedFormat (additive field).
- **Lab:** Windows Sandbox has no System Restore, so test the "unavailable" path there. The real path is the owner's manual check.
- **Done 2026-12-09** (docs/restore-point.md): `SRSetRestorePointW` loaded by hand, BEGIN then END at once, outcomes created, skipped (told by the sequence number), off, unavailable, needsRights, failed, timedOut; the helper request `RestorePoint` with process-wide COM security, a bounded 10-minute wait, a 10-minute rate limit, checks before the snapshot; one point per batch; a sandbox fake; `Operation.restorePoint` (additive); the box with a remembered choice, the point phase, the failure dialog and the result strip; harness self-tests `rpsb` and `rprights`; the lab step is written but not run, and the owner's manual check is open.

### 3f Launcher games: Steam first (M)
- **Done 2026-12-09 (Steam part, branch `claude/launcher-games`):** docs/launchers.md. The wait follows the library (acf in any current library, a settled folder), an emptied key is `Gone`, Steam's per-game places are exact paths exempt only from `OutsideAllowedZone` (scan, apply, restore), saves are reported only (`Plan.saves`), an elevated process never starts Steam. [`steam-handoff` and `steam-cold`](launchers.md) passed in 20261209-192755. The other launchers are rows 3f-2 to 3f-6 in docs/roadmap.md, backups on other drives is 3f-7.
- **Detection.** `UninstallString` `steam://uninstall/<appid>` (and `"...steam.exe" steam://...`).
- **Problem.** steam.exe hands off to the running Steam and exits, so our process-tree wait ends at once and the scan runs before the
  game is gone.
- **Fix.** A launcher-aware wait:
  - poll the library's own state: `steamapps\appmanifest_<appid>.acf` gone, plus the game folder gone or empty;
  - libraries come from `libraryfolders.vdf`, with its own small parser and hostile-input tests;
  - a timeout with "Steam ещё удаляет?" and a "Проверить снова" button.
- **Leftovers:**
  - `steamapps\common\<installdir>` remnants;
  - `steamapps\shadercache\<appid>`, `compatdata`;
  - saves in Documents/AppData found by the usual name anchors (never pre-ticked).
- **Then the other launchers**, each the same pattern with its own state file:
  - Epic: `.item` manifests in `ProgramData\Epic\EpicGamesLauncher\Data\Manifests`;
  - GOG Galaxy;
  - EA app;
  - Ubisoft Connect;
  - Battle.net.
  Each is a slice.
- **Risks:** untrusted input (VDF/ACF parsers), concurrency (waiting on an outside process).
- **Lab:** a fake "launcher" that hands off and deletes later (no real Steam in the sandbox).
- **Owner decision:** should a game's saves be offered at all, or reported only? Default: report only, unchecked.

## Release 0.6: find and act on what users point at
### 3b Uninstall by window (M)
- **Done 2026-12-09 (branch `claude/window-pick`):** docs/window-pick.md. Overlay picker, window list, drops, mapping to a card, `Several`, Steam, packages or the bound forced-removal confirmation. Not done: taskbar and tray icons by UI Automation (they answer `Windows`), a lab scenario, interactive tests of the overlay. The text below is the original plan.
- A "Найти по окну" button on the list toolbar (and in "Ещё"). The cursor becomes a crosshair; it is captured with `SetCapture`, and
  Esc cancels.
- **Hover.** The window under the cursor is outlined with a top-level layered frame and the process name is shown.
- **Release:**
  - window → `GetWindowThreadProcessId` → process image;
  - for UWP hosts (`ApplicationFrameHost`), the real app comes from `GetApplicationUserModelId`;
  - tray icons: `Shell_TrayWnd` notification area through UI Automation, best effort.
- **Mapping.** Image path → the existing owner lookup:
  - who-references / `anchors_of` match to a listed program;
  - for a package, `msix::owner_of`;
  - no match: offer forced removal by the image's folder.
- **Also.** Drag a shortcut or exe onto the window (drop target) → the same mapping.
- **Never acts without the card.** It only opens the program's card.
- **Risks:** security (reading other processes: only `PROCESS_QUERY_LIMITED_INFORMATION`); elevated processes' paths may be unreadable
  without rights (say so).
- **Tests:** mapping from paths (unit); the capture UI in the harness.

### 3c Startup manager (L)
- **Done 2026-12-10** (branch `claude/startup-manager`, docs/startup.md). Signatures followed in [5c](signatures.md). Deferred work includes the toggle of packaged startup tasks (waits for the owner's Task Manager measurement), the GUI journal view (`uni startup --journal` stays), the row menu (Shift+F10) and the list export. [`startup-toggle`](startup.md#lab) passed in 20261210-141423.
- **A new "Автозагрузка" tab** next to Программы and История. One list, grouped by kind:
  - HKCU/HKLM `Run`, `RunOnce` (32 and 64 bit);
  - Startup folders (user and common);
  - logon and boot scheduled tasks;
  - auto-start services (non-Microsoft by default; "показать системные");
  - Explorer-loaded items later.
- **Each row:**
  - the command, the resolved file, its signature (reuse 5c when it is done);
  - the owning program (anchors), last start time where Windows records it;
  - state on or off.
- **Disable is reversible:**
  - Run keys and Startup folders: the same `StartupApproved` values Task Manager uses (`Explorer\StartupApproved\Run`, `Run32`,
    `StartupFolder`, binary 12 bytes), so Task Manager agrees;
  - tasks: `IRegisteredTask::put_Enabled(false)`;
  - services: start type to Manual, with the old value journalled.
- **HKLM rows and services** go through the helper.
- **Delete** only for entries whose file is gone ("битая запись"), into the existing quarantine/registry backup with restore.
- **Risks:** security (helper requests), storedFormat (new operation kind "startup change"), dataLoss (delete).
- **Tests:**
  - StartupApproved encoding;
  - round trip disable/enable;
  - broken-entry delete and restore;
  - Microsoft-signed entries hidden by default.
- **Lab:** one scenario with a Run key, a Startup shortcut, a logon task and a service, toggled off and on through the helper.

### 3d Browser extensions (L)
- **Done 2026-12-10 (branch `claude/browser-extensions`, see `docs/browser-extensions.md`):** part 1 (leftovers, ties, blocks, five policy rules, lab scenario `browser-ext`, run 20261211-210838 PASS after the lab fixes in docs/bugs-lab-scenarios.md (15 found, 0 missed, 0 false deletions, one expected gap)) and part 2 (the manager tab, delete with backup, helper request, open in browser, usage line in the review). Cut: S7 (other users' extensions), S8 (Firefox xpi files), S9b (lab steps for the manager).
- **Two parts.**
- **Part 1 (more valuable): leftovers.** Extensions a program force-installed become findings of that program, through:
  - `Software\Google\Chrome\Extensions\<id>` and the same for Edge, Brave, Opera, Vivaldi (HKCU and HKLM, both views);
  - `ExtensionInstallForcelist` policies;
  - Firefox `distribution\` folders and `extensions` in the install folder.
  Each is evidence-scored and never pre-ticked when the extension is also user-installed.
- **Part 2: a manager.**
  - Per browser and profile it lists extensions read only: Chromium `Preferences` / `Secure Preferences`, Firefox `extensions.json`.
  - Removal goes through the browser's own path:
    - open the extension's page (`chrome://extensions/?id=`) for user-installed ones;
    - for registry/policy-installed ones, remove the key with backup.
  - We never edit a profile file while the browser runs. Editing `Preferences` would trip Chromium's MAC check, so we never do it.
- **Risks:**
  - untrusted input (JSON from profiles: size limits);
  - security (policy keys in HKLM through the helper);
  - dataLoss (policy removal affects all users: block when the policy came from a domain, `Software\Policies` with a GPO marker).
- **Lab:** a fake program that writes an external-extension key; Chrome is not in the sandbox, so part 2 is tested with fixture
  profiles.

### 3g Explorer context menu (M)
- **Done 2026-12-11, stage 1** (branch `claude/explorer-menu`, docs/explorer-menu.md): key set `exefile`, `lnkfile`, `Directory` (measured by the lab `menu-probe`), off marker `ExplorerMenu` in Tauri's product key, hand-off over a named pipe with peer checks, NSIS hooks, the switch in the settings popover. [`own-menu`](lab-scenarios-managers.md) passed in 20261211-221344 with the two WebView2 hand-off checks still open. Stage 2 below waits for signing.
- "Удалить через Uniinstaller" on `.lnk`, `.exe` and folders.
- **Stage 1.** `HKCU\Software\Classes\{lnkfile,exefile,Directory}\shell\Uniinstaller` with `command` → `uniinstaller.exe --open-path "%1"`.
  It shows under "Показать дополнительные параметры" on Windows 11.
- **Stage 2.** The top-level Windows 11 menu needs an `IExplorerCommand` COM server in a sparse package with identity (signed).
  That is the same signing question as a per-machine install, so it waits for the owner.
- **Behaviour.** The app opens (or the running instance gets the path over its single-instance channel) at the 3b mapping: card or forced
  removal.
- **Settings.** An on/off switch; registered at install by NSIS, removed at uninstall; written only to HKCU. (Done in stage 1; see above.)
- **Risks:** security (`--open-path` is untrusted input: it only opens a view, never acts).
- **Tests:**
  - argument parsing;
  - single-instance hand-off;
  - NSIS hooks checked in the lab `nsis-user`-like install of our own setup.

## Release 0.7: unattended and more sources
### 3e Quiet uninstall (L)
Done 2026-12-11 (docs/quiet.md has what was built, the measurements and the shortcuts; the text below is the original plan).
- **Opt-in "Без окон деинсталлятора"** per uninstall and for a batch.
- **Order of trust:**
  - `QuietUninstallString`;
  - MSI `msiexec /x {GUID} /qn /norestart` (exit 3010 = reboot needed);
  - detected installer types:
    - NSIS (`/S`, with `_?=` for a wait-friendly run);
    - Inno (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`; the Inno log of item 7 helps detect it);
    - InstallShield (`-s` only with a response file: skip);
    - WiX burn (`/quiet /uninstall`);
  - unknown types are never guessed: the normal UI.
- **Detection.** Version resources, `.nsi` markers, the `unins000.dat` header, burn bundle registry values. Each detection is shown
  ("тип: NSIS") on the card.
- **Batch.** A truly unattended queue:
  - one confirmation;
  - quiet runs in order;
  - any program that cannot run quietly is listed before the start as "покажет своё окно".
- **Safety.** A timeout per run with "ещё работает" and no kill by default. Reboot requests are collected and shown once at the end.
- **Risks:** irreversible (no wizard to cancel in), concurrency.
- **Lab:** NSIS and Inno test installers in quiet mode, plus an unknown type falling back to its UI. Add `batch-quiet`.

### 3i Package managers (M)
- **Built 2026-12-12** as docs/package-managers.md describes (Q1 upgrades yes: the "Обновить" button). [All three manager scenarios](package-managers.md) passed. The owner's [upgrade check](manual-checks.md) remains open. The text below is the original sketch.
- **Scoop.** `~\scoop\apps\<name>\current` (and `SCOOP`, `SCOOP_GLOBAL`).
  - These apps have no uninstall entry: list them as their own source;
  - uninstall = `scoop uninstall <name>`, run hidden, with output captured into the operation report;
  - leftovers: `~\scoop\persist\<name>`, never pre-ticked.
- **Chocolatey.** `%ChocolateyInstall%\lib\<id>`.
  - Map to the registry entry it created when there is one;
  - uninstall through `choco uninstall <id> -y` when the package has an uninstall script, else the registry uninstaller.
- **winget.** Read the source and id through `winget export` or the COM API (`Microsoft.Management.Deployment`) and show "winget: id" on
  the card. Upgrades are out of scope for an uninstaller unless the owner wants an "Обновить" button.
- **Risks:**
  - running outside tools (the paths come from the user's own environment: trust rules like `expand_for_me`);
  - untrusted input (manifest JSON).
- **Lab:** Scoop can be installed offline in the guest from a bundled copy; Chocolatey likewise; winget is absent in the sandbox
  (read-only part tested with fixtures).
- **Owner decision:** winget upgrades yes or no.

### 3k Installed together (M) - built 2026-12-12, docs/installed-with.md
- Built as: on the uninstall confirmation and on the result, "Установлено тем же установщиком" lists the programs whose Uninstall entry the same traced
  installer run created (trace journals, exact); drivers, runtimes, Microsoft and the same publisher are counted, not suggested. Never pre-ticked; choosing
  them goes through the existing batch confirmation.
- The time rule of the first plan (install dates within N minutes) was measured on three machines and rejected: wrong groups were as common as right ones
  (docs/installed-with.md, "Measured and rejected").
- Scope limit: only installs traced through Uniinstaller give suggestions; the install monitor (3q) would extend it.

### 3j Leftovers with no program (L, report only first) - built 2026-12-12, docs/orphans.md
- Built as: tools menu "Остатки без программы" and `uni orphans [--json|--csv] [--days N]`; one reverse index over every text that names a root, ordered
  exclusions (link, protected, allow list, Windows, owned, installed, referenced, running, run records, recent), groups A (run record whose program is gone),
  C (name looks like a listed program), D (empty), B2 and B (no reference). Report only, no removal button. B and B2 remain counts after
  the [held-out M3 measurement](orphans.md) reached 29% against a 75% threshold. Removal stays a separate decision.
- Original plan, kept for the record:
- Folders in `Program Files`, `Program Files (x86)`, `ProgramData`, `%APPDATA%`, `%LOCALAPPDATA%` that no listed program anchors.
- **Excluded:**
  - Windows, driver and runtime folders (an allow list from real machines);
  - folders written in the last N days;
  - folders with running processes;
  - folders referenced by services, tasks, Run keys, shortcuts or file associations (the reference machinery exists).
- **Shown** as a report with size, last write and evidence ("ни одна программа не ссылается").
- **Removal** only in a later stage, after measuring false positives on real machines (read only) and the owner's word.
- **Risks:** this is the false-positive risk the roadmap rules guard against. A measured false-positive rate is a ship condition.
