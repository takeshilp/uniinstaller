# Roadmap

## Goal (owner, 2026-12-04)
Uniinstaller should work better than 99% of the uninstallers out there. It is for the owner and friends, built because other programs'
interfaces and features disappointed them. From now on there are no compromises:
- a feature gets as much work as it needs;
- every possibility is considered;
- everything rejected or deferred earlier comes back.

Two things still decide:
- **Safety.** The ground rules in CLAUDE.md stay absolute.
- **Quality.** An idea that makes results worse, such as one that adds false positives, is rejected for that reason and the reason is
  written down. Cost and low measured value no longer decide anything.

Every item goes through the `dev` cycle (planner, critic, coder). Each item runs every lab scenario it needs, and only those (docs/lab.md).

## Order
How each open row is built, grouped into releases 0.5 to 1.0: docs/next-plan.md.

| # | Item | Source | State |
|---|---|---|---|
| 1 | **Stage 6 variant F:** dangling HKLM file-type command shells become removable (elevated apply, protected store) | docs/handlers.md "Next" | done (branch `claude/handlers-hklm`, lab run 20261204-140212); the owner's manual check of the rights hint is open |
| 2 | **Interface overhaul** with the desktop UI skills (`ux-heuristics` scored audit of every screen, then a design language from `desktop-utility-design` and `winui-design`): Windows 11 feel (Segoe UI Variable, Fluent icons, Mica), keyboard-first lists and dialogs, High Contrast (`forced-colors`), reduced motion, window state kept across restarts, undo instead of confirmation where it is safe | owner, 2026-12-04 | done (branch `claude/ui-overhaul`, 2026-12-04, slices S1 to S12: tokens and light/dark/system theme with the Windows accent, forced colors, focus-safe redraw and semantics, keyboard model, progress and next steps, human errors, copy and density, review and result, settings popover, window state, batch order, Mica; docs/ui.md "UI style"). Undo is the visible "Восстановить всё" on the result; per-item restore is row 2a. The owner's manual walk-through of the GUI is open |
| 2a | **Per-item restore** (owner, 2026-12-04): restore single items of an operation instead of the whole operation. New core and helper API (`restore(op_id, items)`, public API risk, helper request, history states); needs its own plan and critic. The result rows already have a trailing slot (`.rowend`) and the bar a place next to "Восстановить всё" | owner, 2026-12-04 | done (branch `claude/per-item-restore`, lab run 20261204-205835; details in docs/restore.md; the owner's manual check of the result screen in the real window is open) |
| 3 | **Competitor gap study:** Revo Uninstaller Pro, Bulk Crap Uninstaller, Geek, IObit, HiBit, Wise. Feature by feature, what they do that we don't (Store/MSIX apps, winget/Steam/Scoop/Chocolatey sources, uninstall by window, startup entries, browser extensions...). Each gap becomes a row here | owner's goal | done (2026-12-04, docs/competitors.md: 18 gaps as rows 3a to 3r, the ones not taken with their reasons) |
| 3a | **Store and MSIX apps:** list, uninstall (per user), keep data, leftovers, reinstall | docs/competitors.md, docs/store-apps.md | done (branch `claude/store-apps`; stand-in tests, real read-only check, lab `msix-user` PASS in run 20261205-115210 with `nsis-machine-svc` PASS as the regression; a real removal was never run on the owner's machine, by rule) |
| 3a2 | **Provisioned packages:** deprovisioning for new users through the helper as its own operation kind, the `provisionedOnly` hidden kind, the provisioned list (`AppxAllUserStore` read without rights, readability to be measured), re-provisioning while Windows stores the package, lab `msix-provisioned`. An older build must list such an operation as `Broken`, not as a normal one | docs/store-apps.md "Next" | planned |
| 3b | **Uninstall by window** (drag a target onto a window, tray icon or shortcut) | docs/competitors.md, docs/window-pick.md | done 2026-12-09 (branch `claude/window-pick`; overlay picker, window list, drops, mapping; the taskbar and tray icons answer `Windows` and are a follow-up; the owner's checks of the live overlay are open, docs/manual-checks.md) |
| 3c | **Startup manager:** Run keys, Startup folders, logon tasks, auto-start services; reversible disable | docs/competitors.md, docs/startup.md | done 2026-12-10 (branch `claude/startup-manager`; read, toggle with a journal, broken-entry delete and restore, helper requests, the tab; cut: signatures (5c), package task toggle, GUI journal view, row menu and export; the lab scenario `startup-toggle` is written, not run) |
| 3d | **Browser extensions:** per browser and profile; extensions a removed program force-installed become leftovers | docs/competitors.md | done (branch claude/browser-extensions; cut: other users, Firefox xpi, lab manager steps) |
| 3e | **Quiet uninstall:** opt-in unattended mode with per-installer switches; a real unattended batch | docs/competitors.md, docs/quiet.md | done 2026-12-11 (branch `claude/quiet-uninstall`; MSI, NSIS, Inno, Burn and registered quiet strings, the quiet batch, GUI and harness self-tests done; the lab scenarios `quiet-nsis` and `batch-quiet` are written, not yet run; cut: the `PendingFileRenameOperations` diff, the visible-window hint, the History pill) |
| 3f | **Launcher games:** Steam hand-off uninstall waited on properly (acf and a settled folder, not the process tree), Steam's per-game places, saves reported only; then the other launchers | docs/competitors.md, docs/launchers.md | Steam done 2026-12-09 (branch `claude/launcher-games`; core, GUI and harness self-tests done; lab scenarios `steam-handoff` and `steam-cold` written, not yet run; the owner's real-Steam check is open) |
| 3f-2 | **Epic Games:** games usually have no Uninstall entry: a program source from `ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item` (untrusted JSON), like the MSIX source. Measure on a machine that has it first | docs/launchers.md | planned (L) |
| 3f-3 | **Ubisoft Connect:** likely the Steam pattern (`uplay://uninstall/<id>`, state under `HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs\<id>`); the `Program Files (x86)\Ubisoft` folder with no entry is a 3j case | docs/launchers.md | planned (M) |
| 3f-4 | **EA app:** a hand-off launcher with its own state store; measure first | docs/launchers.md | planned (M) |
| 3f-5 | **Battle.net:** a hand-off launcher; `product.db` is protobuf; measure first | docs/launchers.md | planned (M) |
| 3f-6 | **GOG Galaxy:** its games usually have their own Inno Setup uninstaller, which the tree wait already handles; measure, then likely nothing to do | docs/launchers.md | planned (S) |
| 3f-7 | **Backups on other drives** (per-volume quarantine): what makes Steam leftovers on `D:` removable here (they are Blocked `OtherVolume` today); also forced removal on another drive. Includes the stopgap "empty folder trees on another drive: delete and recreate on restore" | docs/launchers.md, docs/shortcuts-scan.md | planned (L) |
| 3g | **Explorer context menu:** "Удалить через Uniinstaller" on shortcuts, executables and folders | docs/competitors.md, docs/explorer-menu.md | stage 1 done 2026-12-11 (branch `claude/explorer-menu`; classic menu verbs, hand-off pipe, NSIS hooks, switch; the lab `own-menu` written, not run); stage 2 (top-level Windows 11 menu) waits for signing |
| 3h | **Restore point** before an uninstall (optional, next to our own backup) | docs/competitors.md, docs/restore-point.md | done 2026-12-09 (branch `claude/restore-point`; code, helper request with COM security, GUI and harness self-tests done; the real call was never made by an agent: the lab step in `nsis-machine-svc` and the owner's manual check in docs/manual-checks.md are still to run) |
| 3i | **Package managers:** Scoop and Chocolatey apps listed and removed by their manager; winget id and upgrades | docs/competitors.md, docs/package-managers.md | built 2026-12-12 (branch `claude/package-managers`; code, GUI, tests; the lab scenarios `managers-probe`, `scoop-app`, `choco-batch` are written and not run yet, the owner's upgrade check is in docs/manual-checks.md) |
| 3j | **Leftovers with no program:** unowned folders in Program Files, ProgramData, AppData (report only, unchecked) | docs/competitors.md | planned |
| 3k | **Installed together** (bundleware) offered as a group, never pre-ticked | docs/competitors.md | planned |
| 3l | **Shared install logs:** export a trace for friends; imports are untrusted input | docs/competitors.md | planned |
| 3m | **Export the program list** (CSV, HTML) | docs/competitors.md, docs/next-plan.md | done 2026-12-09 |
| 3n | **Windows updates:** list and uninstall the removable ones | docs/competitors.md | planned |
| 3o | **Windows optional features and capabilities:** off and on | docs/competitors.md | planned |
| 3p | **Portable mode** | docs/competitors.md | planned |
| 3q | **Continuous install monitor** for installs started outside Uniinstaller | docs/competitors.md | planned |
| 3r | **Uninstall from the command line** (owner's decision first: the CLI is read only by design) | docs/competitors.md | planned |
| 4 | **Backups:** an on/off switch and a period for automatic deletion (both stores, written through `store_guard`), the total backup size and old operations shown in History | docs/backups.md "Retention", Skipped | built (docs/backups.md "Settings file") |
| 5 | **Honest restore:** "restore all" must not show Failed for an item that ended AccessDenied (nothing was removed). Decide whether restoring a value whose key is gone recreates the key or reports a conflict | the HKLM plan; the 2026-12-03 audit | done (2026-12-04: compare first, "was not removed", a missing key is a conflict, docs/architecture.md) |
| 6 | **5c:** Authenticode signature of the file in "who references this file" (no network revocation check) | docs/research.md section 8 | planned |
| 7 | **Stage 4:** Inno Setup uninstall logs as evidence (own parser of an untrusted file; hostile-input tests; lab Inno scenario) | docs/research.md section 11 | planned |
| 8 | **Firewall rules** into a removed program's folder become removable (backup, restore, lab) | docs/references.md, docs/handlers.md | built, real-system removal off until the lab (docs/firewall.md) |
| 9 | **2b:** RedirectionGuard in the helper and `uni-lab`, with every condition listed in docs/research.md section 7 | docs/research.md 2b | planned |
| 10 | **A2:** signed-out users' hives read with `offreg.dll` in a restricted child process (low integrity, memory-limited job, timeout, crash marker) | docs/profiles.md "A2: abandoned" | planned |
| 11 | **Profiles B:** removing other users' leftovers (prerequisites listed in docs/profiles.md) | docs/profiles.md | planned |
| 12 | **Speed:** start the scheduled-tasks read before `anchors_of`; `anchors_of` per program on threads; a per-request snapshot where many previews run | docs/research.md section 9 | planned |
| 13 | **Rejected ideas, looked at again:** Everything SDK as an optional fast name search; usage traces (MuiCache, the Compatibility Assistant store, Layers, UserAssist by exact path and by recorded shortcut: built on branch `claude/registry-recall`, docs/usage-traces.md; BAM, CloudStore and the AUMID places stay out, docs/next-plan.md); `winapp2.ini` rules (licence first); fuzzy name matching only as unchecked low-confidence findings with their evidence; `jwalk` (measure again) | docs/research.md section 6 | planned |
| 13a | **Usage traces by AUMID:** read the AppUserModelID of the program's shortcuts at `begin` (the same read as `Operation.links`), then offer what Windows recorded under it: `Start\TileProperties` (`W~<path>` keys), `FeatureUsage` values, AUMID-named UserAssist values, Electron's runtime AUMID (`electron.app.*`). Unchecked, in the Traces group, like the other usage traces | owner, 2026-12-09; docs/next-plan.md "Registry recall gaps", docs/usage-traces.md | planned (M) |
| 13b | **Whole-registry search, report only:** walk HKCU and HKLM\SOFTWARE (both views) for values and key names that name the removed program's folder or exe; show them on the card as "упоминания в реестре", no checkboxes. Removal only after false positives are measured, like 3j | owner, 2026-12-09 (Revo's "Advanced" mode does a broad search) | planned (L) |
| 14 | **Known shortcuts:** every `// shortcut:` in docs/shortcuts.md triaged and upgraded where possible | docs/shortcuts.md | planned |
| 15 | **Not checked yet:** Windows 10, cold-cache timings, what MSI tables add over key paths, the rest of the "Not checked" list | docs/research.md "Not checked" | planned |
| 16 | **Release 0.4.0 (published as 0.4.1):** after the owner's manual checks (UAC grant path, the OneDrive operation) and the owner's word | docs/development.md | done (2026-12-05, the owner's word; full lab run 20261205-124033: 18 of 18 PASS, 0 false deletions). The v0.4.0 tag's CI run failed on a test that assumed a canonical `%TEMP%` (GitHub runners use an 8.3 one, which the core rightly refuses); the test now compares text like the core, and 0.4.1 was released instead of moving the pushed tag. The owner's manual checks (UAC grant path, the OneDrive operation, the GUI walk-through) were not done before it and stay open |

Done before this list: the stages in docs/research.md sections 9 and 10, MSI evidence, references, who-references, HKCU handler shells, batch
uninstall, retention of backups (90 days, at start-up).
