# Next plan (after release 0.4.1, written 2026-12-05)

The detailed plan for the open rows of docs/roadmap.md, grouped into releases. It is written so a later session can start any item
without this conversation: what to build, the design decisions already known, risks (the dev cycle's critic keys), tests, lab, docs and
the owner's decisions it needs. The roadmap stays the list of record; this file is the how. When an item is done, mark its roadmap row and
delete its section here.

Rules that apply to every item:
- **Workflow.** The `dev` cycle (planner → critic for dataLoss, irreversible, security, storedFormat → coder), one branch `claude/<item>`
  per item, commit per slice.
- **Lab.** Only the scenarios the item needs (docs/lab.md); a full lab run before each release.
- **UI.** Strings Russian in `ui/strings.js`. The private-use glyphs in `app.js` and `strings.js` are never retyped.
- **Shortcuts.** Every known limit is a `// shortcut:` with a line in docs/shortcuts.md.
- **Docs size.** A doc past ~30 KB is split before it grows.

## Budget notes (weekly limits are tight)
Rough cost per item in agent work, measured on 2026-12-04/05:
- **Small** (one or two files, no stored format): done directly without agents, under 5% of a week.
- **Medium** (4 to 6 slices, one lab scenario): planner, critic and coder, about 10 to 15%. Per-item restore was one.
- **Large** (9 or more slices, new module, new lab scenario): 20 to 30%, often across a rate-limit pause. Store apps was one.
- **Ways to save:**
  - one critic round only;
  - planner and critic on Opus, coder on Sonnet;
  - no harness screenshots beyond dark, light, hc and narrow;
  - run the lab once at the end of an item, not per slice;
  - resume a stopped agent with SendMessage instead of starting a new one.

Sizes below use S, M, L in that sense.

## Before 0.5: owner checks and housekeeping (do first, all small)
1. **Owner's manual checks of 0.4.1** (only the owner can do them; an agent must not elevate on this machine):
   - **Rights.** "Выдать права администратора" through a real UAC prompt: the helper starts, the title pill appears,
     `C:\ProgramData\uniinstaller\<SID>` exists with the admin-only DACL (docs/elevation.md checklist).
   - **OneDrive.** The OneDrive operation's strip and the rights hint on HKLM shell rows.
   - **GUI walk-through** of the new interface on the real window:
     - Mica, the light system theme, "transparency effects" off;
     - a Store app's card (read only: never remove a real package to test);
     - keyboard only, with Narrator once.
   - **Windows 10.** If a friend has it: start, list, theme fallback without Mica.
   - Write the results into docs/manual-checks.md.
2. **Release workflow:**
   - **Release notes.** `releaseBody` is "See the commit history" and `latest.json` carries the same English text. Take the body from a
     file in the repo (`.github/release-notes.md`, Russian, updated per release) so the GitHub page and the updater get the same notes.
     Check whether the updater banner shows `notes`; if it does, keep them short.
   - **Pre-tag check.** `.github/workflows/ci.yml` already runs `cargo test --workspace --locked` on every push. 0.4.0 failed only
     because `main` and the tag were pushed together. The release step becomes: push `main`, wait for `ci` to pass
     (`gh run watch`), then push the tag. Write that into the Release section of docs/development.md.
   - **The dangling `v0.4.0` tag** has no release. Deleted on GitHub at the owner's request.
3. **Docs debt.** Split before anything else is added:
   - `docs/development.md` (39 KB): setup and commands / sandbox and lab / screenshots and harness / release and keys / manual checks.
   - `docs/bugs.md` (29 KB): by area, like `bugs-operations.md`. Done 2026-12-07: operations, scan, lab, ui; `bugs.md` is the index.
   - Near the limit: `docs/elevation.md` (29 KB) and `docs/shortcuts.md` (29 KB). Split on 2026-12-13: `docs/helper.md`, `docs/safety.md` into `docs/hidden-programs.md` and `docs/no-copy.md`, the shortcut lists into `docs/shortcuts-*.md`.
   - Update the CLAUDE.md index.
4. **Keep the UI harness in the repo.** `mock.js`, `shoot.py`, `sets.sh`, `sheet.py` and the self-tests live only in a session scratchpad
   and will be lost. Move them to `tools/ui-harness/` (dev only, never shipped), with a short README in docs/ui.md. Without this
   every UI item must rebuild the harness. **S, but important.** Done 2026-12-07: `tools/ui-harness/`, docs/ui.md "UI harness".

## Registry recall gaps (measured 2026-12-07 on the owner's machine, read only)
The owner reported "0 registry findings" after every real uninstall.
- **Why so few findings.**
  - All of the owner's operations (Termius, Antigravity, Delegator, OneDrive, Music Transfer, Claude) were made by 0.3.0, which had no references
    and no handler shells (their plans have no `references` field).
  - The scan never walks the whole registry. It checks fixed places:
    - Run values and App Paths into the install folder;
    - the program's own uninstall key, usually removed by the uninstaller itself;
    - `Software\<Publisher>\<Name>` and `Software\<Name>` by exact name. These show in "Настройки и данные", not "Записи реестра";
    - since 0.4 also handler shells into the folder, services and tasks.
- **What was left on the machine** after those uninstalls (`reg query /f`, then `uni refs`):
  - `HKCU\Software\Classes\termius`, `\antigravity` (URL protocols) and `\ssh` (taken over by Termius), all with `shell\open\command`
    pointing at the removed exe. 0.4.1 offers their `shell` keys (handlers rule, `uni refs` sees them). It leaves the protocol key itself
    (`URL:termius`, `URL Protocol`), so Windows still lists a protocol with no handler.
  - Two firewall rules for `termius.exe`: report only (roadmap row 8).
  - Usage traces: `MuiCache`, `UFH\SHC`, `Start\TileProperties\W~<path>`, CloudStore tile entries,
    `AppCompatFlags\Compatibility Assistant\Store`. Roadmap row 13, opt-in.
  - `HKCU\Software\Microsoft\OneDrive` and `HKLM\SOFTWARE\Microsoft\OneDrive`: never offered, because `Microsoft` is a reserved vendor key
    (`RESERVED_SOFTWARE`).
- **Status (branch `claude/registry-recall`).**
  1. Protocol key and file-type keys: built (docs/protocols.md). 2. Microsoft products: built as an allow list (docs/safety.md). 4. Usage traces
     and the shortcut paths recorded at `begin`: built (docs/usage-traces.md). The rescan of a finished operation (docs/restore.md) is built; open
     question Q1 is resolved by it.
  3. Firewall rules (roadmap row 8): built (docs/firewall.md): sandbox path tested; the real path passed the lab (run 20261209-012122) and is on
     (`ENABLED = true`, 2026-12-09).
- **Deferred: the AUMID places (now row 13a, release 0.8).** Termius and Antigravity left usage traces only by AUMID or by a known-folder `.lnk` name, never by exe path:
  `Start\TileProperties` (`W~<path>` keys), `FeatureUsage` values, AUMID-named UserAssist values and Electron's runtime AUMID (`electron.app.*`). They need
  a way to tie an AUMID to the program (the shortcut's AppUserModelID read at `begin`, the same read as `Operation.links`) before they can be offered.
- **Lab.** Done 2026-12-07 as the scenario `registry-trail` (docs/lab.md): 0.4.1 removes the three `shell` keys, leaves the protocol,
  extension and file-type keys and the usage traces (run 20261207-164338, PASS). Its `gap` list turns into `owned` as items 1 and 4 land.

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
- **Done 2026-12-09 (Steam part, branch `claude/launcher-games`):** docs/launchers.md. The wait follows the library (acf in any current library, a settled folder), an emptied key is `Gone`, Steam's per-game places are exact paths exempt only from `OutsideAllowedZone` (scan, apply, restore), saves are reported only (`Plan.saves`), an elevated process never starts Steam. Lab scenarios `steam-handoff` and `steam-cold` are written and not yet run. The other launchers are rows 3f-2 to 3f-6 in docs/roadmap.md, backups on other drives is 3f-7.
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
- **Done 2026-12-10** (branch `claude/startup-manager`, docs/startup.md). Cut and left for later: signatures of the program files (`sig.rs`, moves to 5c), the toggle of packaged startup tasks (waits for the owner's Task Manager measurement), the GUI journal view (`uni startup --journal` stays), the row menu (Shift+F10) and the list export; the lab scenario `startup-toggle` is written but was not run (one run before the release).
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
- **Done 2026-12-10 (branch `claude/browser-extensions`, see `docs/browser-extensions.md`):** part 1 (leftovers, ties, blocks, five policy rules, lab scenario `browser-ext`, run 20261211-210838 PASS after the lab fixes in docs/bugs-lab.md (15 found, 0 missed, 0 false deletions, one expected gap)) and part 2 (the manager tab, delete with backup, helper request, open in browser, usage line in the review). Cut: S7 (other users' extensions), S8 (Firefox xpi files), S9b (lab steps for the manager).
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
- **Done 2026-12-11, stage 1** (branch `claude/explorer-menu`, docs/explorer-menu.md): key set `exefile`, `lnkfile`, `Directory` (measured by the lab `menu-probe`), off marker `ExplorerMenu` in Tauri's product key, hand-off over a named pipe with peer checks, NSIS hooks, the switch in the settings popover. The lab `own-menu` is written, not run. Stage 2 below waits for signing.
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
- **Built 2026-12-12** as docs/package-managers.md describes (Q1 upgrades yes: the "Обновить" button). Left: run the lab (`managers-probe` first, then `scoop-app,choco-batch`), the owner's checks in docs/manual-checks.md. The text below is the original sketch.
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
  C (name looks like a listed program), D (empty), B2 and B (no reference). Report only, no removal button. B and B2 are a count until the owner's held-out
  machine passes the ship condition (docs/orphans.md); the removal stage stays a later decision.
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

## Release 0.8: security and evidence depth
- **6 / 5c Authenticode (M). Built 2026-12-12** (branch `claude/authenticode`, docs/signatures.md).
  - A Low-integrity worker in a job with creation-time mitigations verifies the file handle the parent opened under the worker's own token; no network, no revocation.
  - Shown as a row in "Кто ссылается на файл" and as pills and a signer line on the Startup tab; the cache is per window, keyed by file id, size and times.
  - Cut: the window picker's signer, restricting SIDs (the catalog service answers 1062 under them), the SHA-1 catalog fallback (0 extra hits in System32).
  - Lab `sig-offline` (rule 37): PASS with one known gap on 2026-12-12 (the download of a missing Microsoft root not demonstrated); `SIG_OFFLINE_BUILD` is set.
- **6b AppContainer signature worker (M). Built 2026-12-12** (branch `claude/appcontainer-sig`, docs/signatures.md).
  - The worker is a lowbox on top of the Low token, with no capability: it cannot read the user's files or open a TCP connection (lab `sig-container`, rule 38, run 20261212-131032 RISK: six unrelated guest keys and an unproven UNC control); DNS queries through the resolver stay possible and said so.
  - A per-user profile `Uniinstaller.SigWorker` is required (a derived-only SID cannot start a process: 0x80070002); the owner's Q1 default was taken: removed by the NSIS pre-uninstall hook (`--remove-sig-container`, not on an update), left by a portable copy. All workers of a user share the container.
  - Fallback to the Low worker only for a first start that fails, never after a container start and never on a pid mismatch; `Signer.isolated` says which; the user's `Disallowed` store is applied by the parent from the worker's chain thumbprints.
  - Left: first CI run as a measurement; the FAT, 1.1.1.1 and LPAC probes of the plan were cut.
- **7 Stage 4: Inno uninstall logs (M).**
  - Our own parser for `unins000.dat` records: a bounded reader, a fuzz-style hostile-input test set, no allocation from file lengths
    without limits.
  - The logged files, folders and registry entries become evidence (weight like MSI key paths).
  - The research said the gain was small; with the no-compromise rule it comes back, and its weight stays the measured one.
  - **Lab:** an Inno scenario.
  - **Status 2026-12-12:** built on `claude/inno-logs` (docs/inno.md), registry records left out (follow-up: `browser.rs` shape for `HKCU\Software\Mozilla\NativeMessagingHosts\<name>`; name variants without spaces, `NoHesi` for "No Hesi"); lab `inno-keep`, `inno-user` and `batch-quiet` PASS 2026-12-12.
- **R Redesign (L; owner, 2026-12-12).** Status: built on `claude/redesign` (docs/ui.md "Redesign (roadmap row R)"); the owner's real-window checks are open (docs/manual-checks.md). The owner's specification is docs/redesign.md. Done right after 6/5c and 7, before the rest of 0.8,
  so every later item is built in the new interface.
  - Layout: a 240 px sidebar (sections, "Инструменты", "Настройки"), the program list and the detail panel side by side at 1180x800;
    a focused detail view with "Назад" at the 900x620 minimum.
  - Three themes ("Светлая" default, "Тёмная", "Прозрачная" with a 10-65% background transparency) from a title-bar "Оформление" popover,
    saved in the app's own preferences; the colour table, type scale and spacing grid of the spec.
  - Behaviour does not change: uninstall, backup, access and recovery rules, evidence defaults and the confirmation flows stay as they are.
  - Risks: the transparent theme needs a real Windows backdrop (Mica/acrylic) with a gradient fallback and measured contrast at both limits;
    every screen and the UI harness are touched (largeChange). Its own plan, critic and harness shots at 100-200% scaling.
- **8 Firewall rules removable (M).**
  - Status 2026-12-12: built (docs/firewall.md). The removal is WMI by id in the helper, not `INetFwPolicy2` (it has no rule id); the full rule is the backup text.
    Added now: local port lists and ranges (Zoom), delete-on-mismatch at restore, Group Policy and MDM rules reported and never offered. The `PORT_LISTS` gate is on since lab run 20261212-073909.
  - **Lab:** `nsis-machine-svc` removes and restores six rules of the program and keeps the control rule.
- **9 / 2b RedirectionGuard (S to M).**
  - `ProcessRedirectionTrustPolicy` in the helper and `uni-lab`, with the conditions in docs/research.md section 7.
  - **Risks:** security; it must not break the helper's own file moves (lab `crash-resume` and `force-portable`).
  - Status 2026-12-12: built on branch `claude/redirection-guard-2` (docs/redirection-guard.md): the helper and the guarded `uni-lab` commands turn it on, `Look` replaces the existence checks, the elevated-holder refusal in `rm::block` is fixed, lab rule 39.

- **13a Usage traces by AUMID (M; owner, 2026-12-09).** Closes the "Deferred: the AUMID places" gap above.
  - At `begin`, read each shortcut's `PKEY_AppUserModel_ID` (same read as `Operation.links`), store the AUMIDs (additive field, no schema bump).
  - Offer by exact AUMID: `Start\TileProperties` `W~<path>` keys, `FeatureUsage` values, AUMID-named UserAssist values, `electron.app.<Name>`.
  - Unchecked, Traces group, same rules as docs/usage-traces.md (exact match only, never a Microsoft or shared AUMID).
  - Lab: extend `registry-trail` (it already leaves these traces) and turn its gaps into `owned`.
  - Status 2026-12-12: built on branch `claude/aumid-traces` (docs/usage-traces.md "By AUMID"): the IDs of Start Menu, desktop and pinned links are recorded at `begin` (the folder from `own_folder_raw`), the Start tile, FeatureUsage, UserAssist, notification and `AppUserModelId` traces are offered by recorded ID, and the tile and notification path trees by folder; Electron's ID is derived from the exe stem; reserved, shared and still-installed IDs are blocked; lab `registry-trail` (rule 40).
- **13b Whole-registry search, report only (L; owner, 2026-12-09).**
  - Walk HKCU and HKLM\SOFTWARE (both views; read only, no other users' hives) for value data and key names that contain the program's
    folder or exe path (exact path prefix, normalized; also the 8.3 form). Budget the walk (measure first: key count and time on the owner's machine).
  - Skip what the targeted sections already offer; report the rest on the card as "упоминания в реестре", no checkboxes.
  - Removal is a later decision, after false positives are measured on real uninstalls (like 3j).
  - Status 2026-12-12: built on branch `claude/registry-search` (docs/mentions.md): the walk, `uni mentions`, the review card; report only. The measuring protocol (docs/mentions.md "Measuring protocol") is the condition for any removal.

## Release 0.9: all users
- **3a2 Provisioned packages (L).** Coded on `claude/provisioned` (docs/provisioned.md); the text below is the original plan. As the roadmap row says:
  - deprovisioning through the helper as its own operation kind;
  - `provisionedOnly` hidden kind;
  - the `AppxAllUserStore` read (measure readability without rights first);
  - re-provisioning while Windows keeps the package.
  - Older builds must not show the new kind as an ordinary operation: a new `SCHEMA` or a marker they refuse. The critic flagged this.
- **10 A2: signed-out users' hives: rejected by the owner (2026-12-12).** Built and shelved on `claude/offline-hives` (fbead71, never merged):
  `offreg.dll` in the 6b container worker on an admin-only copy. A host test showed that our share-read hold on the hive file is not broken by an
  open that conflicts with it (sharing violation at once), so a sign-in during the copy can get a temporary profile; the owner chose to drop the
  feature (docs/profiles.md "A2: abandoned", docs/bugs-scan.md). Only a VSS-based read could bring it back.
- **11 Profiles B: removing other users' leftovers: rejected by the owner (2026-12-12):** "not a priority; keep only showing the information about
  other accounts' leftover files". The report-only other-users card stays as it is.

## Release 1.0: polish and the rest
- **12 Speed (M).** Built 2026-12-12 on branch `claude/speed-12` (docs/research.md section 12 has the numbers and what was left):
  - Done: the scheduled-tasks read on 4 workers and started before the other programs are read (`scan::prefetch`); `anchors_of` on threads; the Windows Installer registrations on 8 threads; `batch::prepare` reads the list once (the only request that handles many programs: no batch preview exists, so no multi-scan snapshot was built); the registry search on 8 threads.
  - Left: the package read in `others()` (175 ms) is now the largest cost; (lab `nsis-machine-svc` and `msi-keep` PASS 2026-12-12); the timings again on a quiet machine; the cold-cache protocol (row 15) before 1.0.
- **13 Rejected ideas re-evaluated (M each, report only first):** done 2026-12-12 on `claude/reeval-13`, measured in docs/research.md section 13.
  - **Everything SDK.** Keep rejected: its measured value is the two features built below; the rest is another volume or user folders. Revisit with per-volume quarantine.
  - **Usage traces.** Done except BAM (the window cannot read it; docs/usage-traces.md). BAM stays rejected.
  - **`winapp2.ini` rules.** Licence is CC BY-SA 4.0; keep rejected (one program's folder per 135). Revisit the 49 `Detect=<Uninstall key>` entries if users report named misses.
  - **Fuzzy name matching.** Built as the four deterministic look-alike rules, report only, plus `uni lookalikes` (docs/lookalike-names.md). **Gate for removal:** the owner runs
    `uni lookalikes --csv` on two other machines and labels the rows; per rule at least 20 labelled rows over three machines, at least 90% true, no `data` row outside `userData`;
    then a new plan with its own critic (data loss, stored format). Edit-distance and free-prefix matching stay rejected.
    Status 2026-12-13: removal built (S2b); re-measured on M2 and M3 with 0.9.1: no offered row of another program. The owner chose to warn on every `LocalLow` row and turn
    `OFFER` on: done for 0.11 (docs/lookalike-names.md).
  - **`jwalk`.** Keep rejected (15-25 ms per preview at most).
  - **"Your files" for every program** (new, from the Everything measurement): the Documents places by name for every program, report only (docs/launchers.md).
- **14 Known shortcuts (ongoing).** Triage docs/shortcuts.md by user impact; each upgrade is an S or M item. Do the ones that block other
  items first (for example the package bundle and dependency shortcuts before 3a2). U0 to U4 are done (0.10.0). U5 (empty folder trees on another drive, deleted without a
  backup and recreated on restore) was **rejected by the owner** (2026-12-13): the `OtherVolume` block stays (`paths.rs`), an upgrade goes only through a per-volume quarantine.
- **15 Not checked yet** (Windows 10 deferred by the owner 2026-12-14 until a machine is available):
  - Windows 10 (a friend's machine or a VM; Windows Sandbox is Windows 11 here);
  - cold-cache timings;
  - what MSI tables add over key paths.
- **3l Shared install logs (M), built as a report only (2026-12-12, docs/shared-logs.md).**
  - Export a trace as a signed-by-nobody JSON file; import treats it as untrusted: closed schema, size limits, exact match by name, publisher,
    scope, key and version, shown as the card "Из журнала друга"; never evidence, never a removal (S0a measurement, see the doc).
- **3n Windows updates (M).**
  - List: `Win32_QuickFixEngineering` plus the CBS packages through DISM API.
  - Remove only what `wusa /uninstall` or DISM allows (LCUs usually cannot be removed: say so).
  - Through the helper; lab only.
- **3o Windows optional features (M).**
  - DISM API through the helper; on/off; fully reversible, so no quarantine.
  - The "requires restart" state shown.
- **3p Portable mode (M).**
  - Built 2026-12-12 (docs/portable.md). The first sketch below was changed: with `uniinstaller.exe` next to a `portable` marker file only the window state (the WebView2 profile and the window place) lives beside the exe; operations, quarantine, backups and history stay on the machine (owner decision Q1; reasons in docs/portable.md D1).
  - Updater off.
  - The protected store still used for elevated work (the rules do not change); grants of rights only from a place no other account can change.
  - First sketch (kept for the record): `uniinstaller.exe` next to a `portable` marker file keeps its data folder beside the exe.
- **3q Continuous install monitor (L).**
  - A tray watcher: uninstall-key change notifications plus USN journal summaries.
  - It offers to keep a snapshot of new installs.
  - Rejected by the owner 2026-12-12: no resident process is wanted.
- **3r Uninstall from the command line.**
  - Allowed by the owner 2026-12-12.
  - If yes: `uni uninstall <id> --plan <file>` needs the same plan binding as the GUI (show, then apply the shown plan only).

## Order and why
1. **Housekeeping first** (owner checks, CI step, docs split, harness into the repo): cheap, and every later item depends on it.
2. **0.5** gives visible value at small cost:
   - export;
   - backup settings;
   - restore point;
   - Steam, which is a correctness bug today: the scan runs too early.
3. **0.6 and 0.7** close the competitor gaps users notice most:
   - by window;
   - startup;
   - extensions;
   - context menu;
   - quiet;
   - Scoop and Chocolatey.
4. **0.8 and 0.9** deepen safety and evidence, then reach other users, which needs A2 first. The redesign (row R) comes right after
   6/5c and 7 (owner, 2026-12-12), so the later items are built in the new interface.
5. **1.0** is speed, re-evaluations, the remaining gaps and the Windows 10 check.

## Owner decisions collected
| Item | Question | Default if no answer |
|---|---|---|
| housekeeping | Delete the `v0.4.0` tag on GitHub? | deleted at the owner's request |
| 3f | Offer games' saves for removal, or report only? | report only, unchecked |
| 3g | Stage 2 (top-level Windows 11 menu) needs a signed sparse package: do it with a per-machine signed install? | stage 1 only |
| 3i | winget upgrades ("Обновить") in an uninstaller? | no |
| 3j | Allow removal after the report-only stage, once false positives are measured? | report only |
| 13b | Allow removal of registry mentions after the measuring protocol (docs/mentions.md)? Also: the card runs by itself in every review (Q1), not in the preview (Q2), skips the user's registry in a window run as another administrator (Q8). | report only; by itself, review only, skip and say so |
| 3q | A resident tray process at all? | no |
| 3r | A write CLI? | no |
| 4 | Shortest allowed retention period | 7 days |
