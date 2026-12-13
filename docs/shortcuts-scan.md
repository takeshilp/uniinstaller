# Known shortcuts: scan side

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of the scan side;
the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts.md.

- Other users (`profiles.rs`, `env.rs`, one comment per item): report only; the list is in docs/profiles.md.
- References (`references.rs`, `scan.rs`, `app.js`, one comment per item): report only, except the handler shells below; the list is in docs/references.md.
- Handler shells (docs/handlers.md, one comment per item in `references.rs`, `safety.rs`, `scan.rs`, `ops.rs`): only handler shells are removable; both hives since 2026-12-04; shared Windows bases, SystemFileAssociations, `Directory\Background` and extension keys are no shape; a shell with another program's verb or other commands in the other root is blocked whole; only dangling commands are offered (a rescan offers the rest, a file-only forced target gets none); an existing shell of a removed item is left untouched at restore; compare then delete by name; the Explorer notification is not verified; a shell with a `ddeexec` verb is report only; the owner and user-dependent-text rules are for HKLM and the own root only; the system environment is read once per process (`expand.rs`).
- Rescan hint (`ops.rs` `rescan_may_find`, docs/handlers.md "Rescan hint"): the count is an upper bound (it does not judge K2's every-command rule or whole protocol keys), so the window shows no number; only `Block`s with a `path` (usage traces, firewall rules, handler commands) are counted, not Steam, MSI or package blocks; services blocked only by dependents this apply removed (`sysobj.rs`) are not counted; upgrade: judge a counted shell as K2 does if users see a hint that finds nothing.
- Who references this file (`who.rs`, `app.js`, one comment per item): report only; the list is in docs/who-references.md.
- Other volumes (`scan.rs`, `paths.rs`): leftovers on another local NTFS drive are no-copy rows (docs/safety.md "Deletion without a copy"); other kinds of drive are shown as Blocked `OtherVolume` until per-volume backups exist (roadmap 3f-7).
- Your files (`launcher::doc_places`, docs/launchers.md): Documents places only (`Documents\<name>`, `My Games`, `Saved Games`), no Public Documents, no OneDrive copy when Documents is not redirected, no other drive; upgrade when users report files elsewhere.
- Look-alike folders (`lookalike.rs`, docs/lookalike-names.md): removal of `otherVendor` and `squashed` rows is on since 0.11 (Weak, pre-checked since D1), `suffix` and `noPublisher` are report only; the data warning is every `LocalLow` row plus the save marks, so a `Roaming` or `Local` folder that keeps user data under other names (a VPN client's configurations) is offered without it; the anchor side knows registry programs only (a portable tool or a mod manager with a game-named folder, and the publisher folder of a ProgramData row, are not anchors); a forged row is judged as `otherVendor` or `squashed` with empty remainders; the Epic records block reads `Data\Manifests\*.item` only (one launcher); `UserDataLikely` knows five folder names and `steam_autocloud.vdf`; the walk stops at 10,000 entries and a plan offers 20 rows; folders only (no registry key by look-alike name); two levels only; registry programs only (no forced removal, package, Microsoft or manager program); the suffixes `-updater` and `-desktop` only; the generic-word list and the tool-manager list come from one machine; Microsoft is recognized in English and Russian only (`scan::is_microsoft_any`); the sibling guard compares whole words of the other programs' names (`orphans::rules::tokens`, words under three letters are not compared), so a program whose name shares a rest word hides the row (fails closed).
- Launchers (`launcher.rs`, `native.rs`, `scan.rs`, one comment per item, docs/launchers.md): the bare `steam://` form (no exe) is not supported; a cancel in Steam's dialog is not seen (the wait ends on the user's stop or the timeout); completion is the acf plus a stable folder, not Steam's own event; an elevated process with Steam not running is refused (`STEAM_START_FIRST`); operations made before the feature get no Steam places; Steam's `.url` shortcuts, `compatdata` and other games' stale empty keys are not offered; saves are found by name in Documents only (see the "Your files" line above); leftovers on another non-NTFS or remote drive stay Blocked (roadmap 3f-7), a local NTFS drive gives no-copy rows; the lab has no unelevated cold run.
- Browser extensions (`browser.rs`, `browser/list.rs`, `ops/browser.rs`, one comment per item, docs/browser-extensions.md): Brave, Vivaldi, Opera, Yandex and Mozilla roots are from documentation, not measured; forks outside the table are found only by the `StartMenuInternet` probe layouts; policy roots are read in the 64-bit view only; a host whose manifest lies outside the program's folder is offered only when its exe lies inside (the manifest file itself is not offered); an HKCU forcelist value of a per-user program is removed through the manager (a policy key needs administrator rights); `ExtensionSettings`, `policies.json` and `ExtensionInstallAllowlist` are report only; only the highest forcelist number is removable; a forcelist key that becomes empty stays; keys written before this release have no id tie; the extension's own data is not backed up; manifests are read at most 64 KB, profile files 16 MiB, `Registry.pol` 4 MB and 64 files (a bigger file is unread, never "no extensions"); HKCU keys do not feed the id capture in an elevated or protected-store operation; Firefox opens `about:addons` only (no per-extension page); the manager opens an extension's page and never edits a profile file; other users' signed-in profiles are not read for extensions and Firefox `.xpi` files in an install folder are not offered (slices S7 and S8 of the plan were cut); the lab has no manager steps (S9b); "running" is any process with the browser's exe name; at most 100 profiles per browser and 5 000 extensions per profile are listed; every `problem` call re-reads the host manifests and extension keys (about 25 manifests), upgrade: cache them per scan if it ever shows.
- Threaded walk (`paths.rs`): a tree over 500 entries with a read error, more entries than the limit or two uninstaller names is walked again sequentially (that order decides those results); make it order-exact if such trees are common.
- Aliased install dirs (`scan.rs`): 8.3, trailing-dot, junction or SUBST install paths are rejected.
- Shared references (`safety.rs`): registry text is matched as normalized text, so 8.3 and other alias spellings, folders reached through a junction or SUBST (anchors are canonical), comma-separated lists, a folder followed by arguments without a trailing backslash and unexpanded REG_MULTI_SZ items are missed; resolve each path-like token if a lab run or user report shows one slipping through.
- Shared containers (`scan.rs`): a key or settings folder shared with another app is blocked whole, so the target's own values and files inside it are not offered; add per-value and per-file candidates if lab recall asks for them.
- Shared apps without a folder (`scan.rs`): an app with no InstallLocation whose uninstaller and icon do not share a folder is not seen by the reference rule; a stale entry of an older version of the same product blocks the target's version-free settings (fail closed).
- Settings key case (`safety.rs`): `key_holding` compares with `RegPath::same` (ASCII case) and `below` (Unicode case), so non-ASCII names that differ only in case are not seen as equal; compare lowercased paths if one shows up.
- Scoring (`safety.rs`): weights and the DOC_EXT / DATA_DIR_NAMES lists are not calibrated.
- Windows Installer evidence (`msi.rs`, `scan.rs`, `ops.rs`, one comment per item in the code): the list is in docs/msi.md; MSI apps with an empty InstallLocation are covered only through it.
- Install tracing (`trace.rs`, one comment per item in the code):
  1. Attribution: none per process (no ETW or driver); background writes in scope enter the delta. Reverts need a reference to the program's folder and
     trace-only objects away from it score +50. Upgrade with ETW in the elevated helper.
  2. Session memory: the "before" snapshot stays in memory for the whole session (about 190 B per object), the second capture is streamed; an app restart or a
     reboot loses the session. Persist the "before" snapshot for installs that span a reboot.
  3. File comparison by size + mtime only; hash files in the install zones if a lab run shows a miss.
  4. Not captured: Classes, Services, scheduled tasks, `HKCU\Environment`, `SOFTWARE\Microsoft` (except Uninstall, Run, RunOnce, App Paths), desktop subfolders,
     protected trees, temp, other users, install folders outside the zones. Add with the stage-3 adapters.
  5. Noise rules are folder names below the capture root; there are none for the registry.
  6. Linking needs exactly one new visible Uninstall entry; updates, reinstalls and bundles stay unlinked.
  7. Hidden components make a journal untrusted only after the program's own uninstaller ran; the card and the preview do not check them.
  8. `find_for` parses every journal, newest first; add an index if users keep hundreds.
  9. Journals in the user store are user-writable and hold the previous data of attributable values in clear text: the checksum and the `Altered` check catch corruption and partial edits, not a same-user forgery that recomputes both (out of the threat model; an elevated process reads only protected-store journals). Upgrade: a keyed MAC with a DPAPI-wrapped key, together with the manifests, once either gets a reader with more rights than its writer (tracing through the helper).
  10. Revert shapes: named Run values, App Paths default values and vendor keys only, and only when the new text points into the confirmed install folder; no
      reverts without a confirmed folder.
  11. Modified files and deleted objects are report-only (no content backup); deleted paths are stored in lowercase.
  12. A trace-created folder that is blocked as a whole hides the heuristic children inside it (same class as "Shared containers").
  13. The weights +100, +50 and +50 are not calibrated.
  14. Lab coverage: one per-machine NSIS trace scenario; add traced MSI and per-user scenarios. Mark-of-the-Web is checked by hand only
      (`docs/development.md`).
  15. Downgrade: 0.1.x lists schema-2 manifests that use the new variants as Broken.
- Installed together (`installed_with.rs`, `app.js`, one comment per item in the code, docs/installed-with.md):
  1. `journal_mates` parses every journal on each call (as `find_for`); add an index if users keep hundreds.
  2. Scope: only installs traced through Uniinstaller give mates, and only journals the process may read (`store_guard`); untraced bundles are not found
     (the time rule was measured and rejected); a background install monitor (3q) would give the same evidence.
  3. Exclusions by name words: a driver or runtime named without them ("Realtek USB Audio") is suggested (never pre-ticked); upgrade: driver-store links or
     MSI UpgradeCode families.
  4. Microsoft is never suggested, even when a traced installer created it (VS Code bundled by another installer).
  5. `pub_key` has one suffix list; two spellings beyond it count as different publishers.
  6. A mate's key that a later, different install re-created under the same name is not detected.
  7. No block on the outcome, the card, the batch confirmation or a batch result.
- Forced removal (`force.rs`, one comment per item in the code):
  1. No window picking ("Hunter mode"): a WebView cannot be a drag target over other windows; pick the exe instead, add a picker with a native overlay.
  2. Uninstallers are found only by `unins*` names directly in the folder; deeper folders and other names (`remove.exe`, `setup.exe /uninstall`) are missed, widen this if users report misses.
  3. A folder inside a listed program's folder is refused (`ListedHow::Inside`): plugins and mods dropped into a host cannot be forced.
  4. Unlisted Uninstall keys whose uninstaller is gone are ignored; adopt them as the target's own entry if they show up as leftovers.
  5. Services (including svchost `ServiceDll` services and drivers) refuse the pick; scheduled tasks are not checked, the scan offers them instead (never Safe).
  6. The MSI component scan reads every component key on each check, the values on up to 8 threads since roadmap 12 (514 ms with one thread, 175 ms with eight); cache it per session if it gets slow.
  7. Version info uses the first translation only; the main exe is the single exe in the folder or the one whose stem equals the folder's name.
  8. The identity check runs at begin; a program installed later around the folder is seen only by the usual scan and apply blocks.
  9. File-only identity has no neighbouring files; references are matched to the exact file only.
  10. A forced folder on another drive: every file candidate on a local NTFS drive is a no-copy row (deleted without a backup, docs/safety.md), on another kind of drive it is Blocked `OtherVolume`; most portable programs on the owner's machine are on `D:`.
  11. The name rule runs at begin only; the GUI hint is static and the review strip says when name search was skipped.
  12a. An exe whose sibling exes lack version info gives a file-only identity (`widen`); the user picks the folder to take it whole.
  12b. A listed program that owns the pick through none of its folder, its MSI components or a same-named shortcut is not seen.
  13. TrustedInstaller is checked on the pick and its folder only; SYSTEM-owned tool folders such as `C:\Program Files\MSBuild` pass; an unreadable owner refuses.
  14. The upward MSI rule claims a whole folder for one file (fail closed).
  15. An exe widens to its folder only with no other exe or the same ProductName; otherwise file-only, and outside the zones the file itself is then Blocked `OutsideAllowedZone`.
  16. Shortcuts are resolved by the file dialog only; core accepts an `.exe` or a folder.
  17. The clean-exit gate sees only the launcher's exit code (an NSIS uninstaller copies itself and the launcher exits 0).
  18. Lab, `force-*`: the 1-to-5 comparison of an `expect_force` scenario skips folders the inventory could not read; the real data shapes of the SCM and Windows Installer checks are proven by `force-service` and `force-msi-bare` only for one product each.
  19. `ops.rs` `force_start`: "Удалить остальное по пути" prefills only the operation's recorded install folder (a local absolute path that is a plain folder now); it never guesses from the uninstaller's or the shortcuts' folders, and a missing or linked folder falls back to the dialog with the reason (docs/force.md "Prefill from an operation"). Upgrade: more sources, each through `force::check`.
- Services and tasks (`sysobj.rs`, `scan.rs`, `ops.rs`, one comment per item in the code, details in docs/services.md):
  1. Detection is by reference only (image, `ServiceDll` or an exec action into the confirmed folder or picked file): no trace evidence (services and tasks are not captured), no name match, and an app without a confirmed folder gets none. Add a trace capture of service names and task paths when the budget allows.
  2. Preselected like every unblocked row (`default_selected`, D1); the tier comes from the uncalibrated weights (65 Review, 80 Safe when the program is gone). Revisit with lab statistics.
  3. Any dependent blocks, including one of the same program and a group dependency; remove the program that owns the dependent first; that removal frees it, so search again after the apply ("Искать остатки снова").
  4. The stop waits 30 s with no stop button and never kills; services are not registered with the Restart Manager, so a service that does not stop ends Locked and can be retried by hand or after a restart (docs/locked.md). Add a "stop waiting" button.
  5. A service the SCM only marked for deletion ends `Removed` with a detail; there is no per-item PendingReboot status.
  6. Restore sets only the `CreateServiceW` fields and delayed start through the API; the other values (description, failure actions, triggers, parameters, security descriptor) are written into the key and apply at the latest after a restart. Account passwords are not restored.
  7. Tasks with a stored password cannot be recreated, and a task's security descriptor is not backed up.
  8. Only the direct parent folder of a removed task goes (an emptied vendor folder above it stays), the History row does not show that a folder went, the restored folder has its DACL but not its owner; the `TaskCache` tree entry and the svchost group list entries stay.
  9. Non-exec task actions are not matched, and a task that has one is Unsupported. The working directory is not matched.
  10. Indirect display names show the key name.
  11. Non-elevated, a service with an unreadable `Security` subkey is Unverifiable (9 of 38 third-party services on the owner's machine) and tasks the user cannot read are not seen. The fix is to restart as administrator before removing anything; an operation made without rights cannot be continued with rights, but "Удалить остальное по пути" starts a forced removal of its folder, which can be run with rights.
  12. Drivers and per-user services are report-only.
  13. Backups made with rights live in the protected store (docs/elevation.md): an elevated process restores only from there, so a tampered user-store manifest cannot make it create a LocalSystem service or a SYSTEM task; a 0.3.x operation in the user store is read-only when elevated.
  14. A per-user `%VAR%` in a task of a principal that is not the current user is not expanded, so that task is not found; machine-wide text is expanded in the system environment and a task by its principal (closed 2026-12-04, `sysobj.rs`, `expand.rs`); report records still use the process environment (`references.rs`).
  15. A recreated service or task that differs from its backup ends Conflict although it exists again.
  16. Each scan enumerates all services and tasks once, the tasks with 4 workers started before the other programs are read when the folder is guessed (roadmap 12); cache per session if previews get slow (111 s for 282 programs in a debug build, 90 s for 135 rows in a release build before roadmap 12).
  17. Lab: a running service, a custom security descriptor and password tasks are not exercised (the payload is not a service binary).
  18. The "outside the program's folder" rule checks Program Files roots only and fails closed: the program's own second folder (its x86 half, the vendor's Common Files) blocks too; widen `own` to the program's other registered folders if users report blocked services of their own program.
  19. An existing program whose owner cannot be read blocks the service (fail closed); measure on real data before relaxing.
  20. The task reader (`sysobj.rs`, roadmap 12): the folders are listed on one connection and read by 4 workers with their own connections; a task moved to another folder, or a folder deleted, while the workers run can be missed or read twice (the one-connection walk has the same window, narrower). Upgrade: dedupe by path if a lab or real run shows a duplicate.
  21. The scan prefetch (`scan.rs`, `ops.rs`, roadmap 12): the tasks, shortcuts and references are read for the folder guessed before the gates run (a package's root, else the InstallLocation or the uninstaller's folder; none for a launcher game or a forced target's references); a rejected folder is read for nothing and a wrong guess is read again by the scan. It costs time only. Upgrade: none.
- Store and MSIX apps (`msix.rs`, `inventory.rs`, one comment per item in the code, details in docs/store-apps.md):
  - `NonRemovable` is not in WinRT: such packages are listed and their removal fails with Windows' text. Upgrade: if users meet it often.
  - Only the current user's packages are listed. Upgrade: with other users' packages (roadmap 11).
  - Dependencies and the App Installer source are read for one package (card, `find_app`), not for the list; dependents are computed when a removal is confirmed. Upgrade: if the list needs them.
  - The package read runs after the registry read, then the list is sorted again (190 ms warm, release). Upgrade: two threads if the list gets slower.
  - Package logos are PNG files inside the package only (the plain or the first scale-qualified file); another format or a missing file keeps the letter tile. Upgrade: render other formats.
  - Package sizes are lazy (one call after each load of the list): a sort by size puts packages with an unknown size last until it arrives. Upgrade: none needed unless the call gets slow.
  - Every scan (preview, search for leftovers) reads the whole package list again, about 175 ms warm in a release build (more while the prefetch threads compete with it, docs/research.md section 12); it is now the largest single cost of a preview; nothing is cached across scans (the owner's question 2: no). Upgrade: cache it for the length of a batch or an apply, or read only the fields `others` needs.
  - Not scanned (Windows owns them and removes them with the package): Start and taskbar pins, execution aliases, AppX ProgIDs and protocols, AppContainer firewall rules, packaged services and tasks. A package's shortcut is found by the family name only. Upgrade: read the Start layout if users report leftover pins.
  - The data folder is the only package place offered; `MutablePath` (ModifiableWindowsApps) is report only. Upgrade: if a lab run shows Windows leaving it.
  - A package removal this process did not record is treated as possibly still running for 15 minutes after `removal_started`, so its kept data is not rolled back sooner (`package.rs`). Upgrade: drop the floor if lab rule 26g shows `Servicing` alone tells.
  - The helper waits 15 minutes for a package removal and the client cannot stop it (`helper.rs`). Upgrade: a stop request on the pipe.
  - The start-up sweep of unsettled package removals reads the own store only; a protected one waits for the helper and for the card to be opened, its data safe in the backup (`main.rs`). Upgrade: a sweep through the helper.
  - `backup_bytes` does not count the fresh folder a package swap moved aside (`ops.rs`). Upgrade: walk `q`.
  - Bundles are removed by the main package's full name; not lab-proven (`msix.rs`). Upgrade: a bundle lab package.
  - The GUI repeats `ops::is_unsettled` to disable the purge item (the core still refuses); the App Installer source of a package is plain text with a copy button, never opened; dependents in the dialog come from the listed packages only (`app.js`). Upgrade: the core sends the flag; `AddPackageByAppInstallerFileAsync` after a confirmation; a lab package with an optional package.
- Protocols and file types (`references.rs`, `safety.rs`, `scan.rs`, docs/protocols.md, one comment per item in the code):
  1. `type_problem`: a protocol or ProgID key is offered only with a dangling shell; other values, subkeys, a bare-named icon, a live twin in the other root or a package declaring the scheme fall back to the shell. Upgrade per value if a measurement shows dangling keys with them.
  2. `package_declares`: the current user's package repository only (not other users', not provisioned packages).
  3. `scan.rs` K2: a blocked protocol or ProgID key is not listed; its shell is.
  4. Not touched: `ApplicationAssociationToasts` values, `UrlAssociations\...\UserChoice`, `FileExts\.ext\UserChoice` and `OpenWithProgids` values in other extensions.
  5. `ext_problem`: an extension that cannot go whole loses only its default value; system extensions are never offered; a ProgID with a `@` FriendlyTypeName falls back to its shell. `SYSTEM_SCHEMES` is a fixed list: a scheme Windows adds later is protected only by the other rules.
- Usage traces (`usage.rs`, docs/usage-traces.md): the places read are MuiCache, the Compatibility Assistant store, Layers and UserAssist, exact path, no 8.3; UserAssist and FeatureUsage names with a GUID outside `KNOWN_FOLDERS`, UFH\SHC, CloudStore, BAM, jump lists and toasts are not read (the AUMID places are read since 13a, next item). At most 5,000 values read per place and 300 kept (`MAX_READ`, `MAX_KEPT`); upgrade: raise them or page the group when a machine hits them.
- Shortcut paths at begin (`ops.rs` `begin`, `usage.rs`, docs/usage-traces.md): only the Start Menu and desktop shortcuts into the program's folder (`own_folder_raw`: the InstallLocation, else the uninstaller's and icon's folder), at most 50; matched for UserAssist and FeatureUsage values only; a failed read records none. Upgrade: more link places when measured.
- Usage traces by AUMID (roadmap 13a, `usage.rs`, docs/usage-traces.md): Electron's runtime ID is derived from the exe stem, generic stems are skipped, the `productName` in `app.asar` is not read (upgrade: a bounded asar-header reader when a measured app differs; an untrusted-file parser, so it gets its own critic); an ID set only at run time (`SetCurrentProcessExplicitAppUserModelID`) without a shortcut or pin is not recorded (upgrade: read the window AUMIDs of the program's processes at begin, `finder::window_aumid`); Microsoft products' own IDs (VS Code, PowerToys) are never offered, also when that product is removed (upgrade: tie them through `safety::ms_product`); an ID another program uses without any shortcut or pin is not seen, and another Electron app whose `productName` equals the stem of this exe but whose exe has another name is not seen (upgrade: read the asar `productName` or other programs' window IDs when a false tie is reported); the emptied parent keys of a path tree (`W~D:\2Programs`) stay, they hold no value (upgrade: never); a tree with a file (or the install folder itself) still present is blocked whole, not offered key by key (upgrade: offer the gone keys when measured); at most 20 IDs per operation; the FeatureUsage subkeys read are the four measured ones.
- Microsoft products (`safety.rs` `MS_PRODUCTS`, `scan.rs` F2, docs/safety.md): only OneDrive, PowerToys and Teams; the whole product key is offered, never a value or a subkey, and only for its own Win32 program; a product with no measurement is not offered. Upgrade: one line per measured product.
- Firewall rules (`firewall.rs`, `scan.rs` K3, docs/firewall.md, one comment per item in the code):
  1. The unit is one rule of the local store, by id; only rules whose every field the WMI create can set are removable: local port lists and ranges are removable (`PORT_LISTS`, on since the lab run 20261212-073909); remote-port lists and ranges, addresses, ICMP types, `LPort2_20`, `RA42`/`RA62`, `TTK*`, `LUOwn`, `LUAuth` and `LPort=RPC` are report only. Upgrade: map them when the lab shows the create keeps ids and bodies.
  2. The local persistent store is written; the Group Policy and MDM stores are read and reported, never candidates (the MDM path is unverified: absent on the measured machine); the active store is not read and a rule Windows regenerates is not detected. Upgrade: measure a managed machine.
  3. Retired 2026-12-12: a created rule that reads back differently is now deleted again and the item is `Failed` (docs/firewall.md).
  4. Per-user operations cannot tick firewall rows (no administrator rights, docs/elevation.md); they show as rows that need rights.
  5. `PORT_LISTS` (`firewall.rs`) is `true` since lab run 20261212-073909 proved the three port shapes; setting it to `false` makes those rules `Unsupported` on the real system again.
  6. An equal rule re-created under another id (the program was reinstalled) is not detected at restore; the old id is created too. Upgrade: skip it when users report duplicates.
  7. Size limits: a rule text over 4096 characters or more than 64 port values is report only (`MAX_TEXT`, `MAX_PORTS`). Upgrade: raise them if a real rule needs it.
- Window finder (`finder.rs`, `src-tauri/src/finder.rs`, `src-tauri/src/picker.rs`, `app.js`, one comment per item in the code; docs/window-pick.md):
  1. Hosts, runtimes and browsers are recognised by image name only; the hosted program (a `rundll32` DLL, `javaw -jar`, a COM surrogate, a PWA id) is not read. Upgrade: `NtQueryInformationProcess(ProcessCommandLineInformation)` with `PROCESS_QUERY_LIMITED_INFORMATION`.
  2. The browsers' default AUMIDs are a short table; a missing one only drops the "web app" note. Upgrade: extend the table when a browser shows up wrong.
  3. The temp folder is a plain `Temporary` answer; the installer's own product is not looked up. Upgrade: map a running installer to the program it installs through the trace module.
  4. An advertised MSI shortcut maps by product code to a listed program only. Upgrade: read the product's own entry when it is not listed.
  5. A cancel of the picker by deactivation (Alt+Tab, a click elsewhere, a lock) leaves the main window minimized, so no focus is stolen. Upgrade: restore without activation once `SW_SHOWNOACTIVE` is shown to keep a maximized window maximized.
  6. Drag and drop does not reach a window started as administrator (UIPI blocks OLE drops from Explorer); the hint is hidden there. Upgrade: none.
  7. The highlight frame has no 1 px inner contrast line and the label uses the system GUI font at the system DPI. Upgrade: draw the line and read `SystemParametersInfoForDpi` at the monitor's DPI if either is hard to see.
  8. Taskbar buttons and tray icons answer `Windows` (the shell's window); mapping them needs UI Automation with timeouts. Upgrade: slice 6 of the plan (taskbar `Appid`, tray `NotifyIconSettings` by stem, FileDescription and ProductName).
  9. The page keeps one finder state; a second pick replaces the first. Upgrade: none needed, the core runs one pick or mapping at a time.
  10. The picker has no automated test of the live overlay (it needs a running Tauri app and an unlocked desktop); the watchdog and the panic guard are checked by reading only. Upgrade: a mock-runtime test with an injected restore callback.
  11. The minimize after `Ready` and the restore are queued to the main thread separately; a pick ended within a few milliseconds of `Ready` could restore before the minimize is handled. Upgrade: send the minimize through the same `run_on_main_thread` queue as the restore.

## Managers (docs/package-managers.md)
- Scoop itself and the `chocolatey` package are not listed as programs.
- `choco.rs`: a Chocolatey package maps to a registry program only through its `.registry` snapshot and one-to-one; several keys or several claimants make a label with no route. Meta folding only with exactly one mapped dependency. Dependencies are never removed with the package.
- `places.rs`: only Scoop's own `<root>\cache` (a custom `SCOOP_CACHE` is not offered), at most 200 cache files, offered only for the app's own name; Chocolatey's record only for a program that has its own entry.
- `scoop.rs`: a missing or foreign `current` (Scoop's `no_junction`) gives a row without a route; upgrade: read the newest version folder and run it through a path under the app folder after measuring.
- `force.rs`: a pick inside a Scoop app maps to the listed program; a pick inside any other manager folder is refused. The window finder maps through the same check and has no mapping of its own.
- Global Scoop (`scoop-global:`) is listed and never run; upgrade: a script under an admin-only root after measuring its ACL.

## Orphans (docs/orphans.md)
- `orphans.rs`: depth 1 only; a container folder is owned whole (18 depth-2 rows on the owner's machine, no orphan among them); upgrade when the owner's machines show orphans one level down.
- `orphans.rs`: only the seven known folders of the current user are scanned; other drives, drive tops, Documents and other users' profiles are not; upgrade on the owner's word.
- `index.rs`: matching is lexical and permissive (prefixes cut at spaces, at most 16 per component and 32 occurrences per text, counted in the facts); it can only remove rows, never add; upgrade when the counts show cuts.
- `disk.rs` (`walk_light`): recency is max(mtime, ctime) of the folder and its entries; a walk cut by the cap, the deadline, an error or a cloud placeholder counts as recent.
- `rules.rs` (`KNOWN_*`): the allow list is by name per root, from three machines; upgrade as the owner's labelled machines add entries.
- `orphans.rs`: run records are MuiCache, Compatibility Assistant, Layers and UserAssist only (BAM needs rights), matched by path-component names; a portable program never run here looks orphaned and B and B2 say so.
- `orphans.rs`: tasks hidden from a standard user are not seen; the `rights` line is shown; upgrade: a second run as administrator by the owner.
- `orphans.rs`: signed-out users' per-user programs are not seen (only loaded HKU hives are read); machine-wide rows get the shared pill when other profiles exist.
- `orphans.rs`: the vendor-key walk is depth 6, 300,000 keys, string values only; a cut makes the report incomplete; roadmap 13b's whole-registry walk replaces it.
- `orphans.rs`: GUID folders are matched to Uninstall key names, MSI product codes and dependency providers only.
- `orphans.rs`: process images of elevated processes are unreadable without rights (counted, not incomplete).
- `orphans.rs`: no cache between passes: each search reads everything again (2 to 6 s), one pass at a time (`OrphanSlot`); upgrade when it is slow on an owner machine.
- `app.js` and `orphans.rs`: report only, no checkbox and no removal; groups B and B2 are a count until the ship condition passes (`SHOW_NONE_GROUP`); removal is a later hand-off to the forced removal.
- `orphans.rs`: excluded rows are kept up to 2,000 and the rest counted per reason.
- `rules.rs`: the group A demotion knows moves by exe basename and renames by listed names only; a program moved and renamed at once and never run again stays A ("Похоже").
- `orphans.rs`: the deadline is 60 s per pass, fixed (Q10); upgrade when a measured machine nears it.

## Inno Setup logs (docs/inno.md)
- `ops.rs` (`begin`): a failed read or check of the log leaves the operation without a manifest, exactly as before roadmap 7; upgrade: show the reason on the card.
- `inno.rs`: versions outside 1048-1055 and the ANSI string forms (marker `0x00..0xFD`, positive `0xFE`) give no evidence; upgrade: add a version or a form when a measured log shows it.
- `inno.rs`: at most 5,000 paths and 4 MiB of path text, the rest in log order is dropped; upgrade: raise them if `real_system_inno_counts` nears the cap.
- `inno.rs`: an AppId that is not ASCII or fills its 128-byte field gives no evidence; a path with `~` anywhere is dropped (8.3 spellings, 0 measured).
- `inno.rs`: a path any of whose records carries a flag outside the whitelist is dropped whole (18,826 such records measured, all inside the install folders).
- `inno.rs`: registry, INI, run, shared-count and association records are never evidence; upgrade: a `browser.rs` shape for 3-level native-messaging keys (`HKCU\Software\Mozilla\NativeMessagingHosts\ShareX` was missed in the measurement).
- `inno.rs`: a read blocked inside the kernel (an oplock held by another process) blocks `begin`; only a slow read is cut by the 5 s deadline; upgrade: an overlapped read with cancellation, if a user reports a hang.
- `inno.rs`: the DACL of the log's folder is not read (a writer who can delete and recreate the file through the folder without a right on the file itself); the third tier keeps only name-bound folders directly in the AppData roots.
- `scan.rs` (section N): a logged folder of another name that later holds user data is offered at Weak 35, pre-ticked; `.url` files in the Common Start Menu are not offered (protected `ProgramData\Microsoft`).
- Doc only: forced removal never reads a log; the Inno caps reuse `W_MSI` and `W_MSI_FOLDER`, which are not calibrated.

## Signatures (docs/signatures.md)
- `sig.rs`: revocation is never checked; a stolen, later revoked certificate shows valid; upgrade: an online check on an explicit click, after the owner's word.
- `elevation.rs` (`worker_token`): no restricting SIDs (the catalog lookup fails with 1062 under every set tried); the Low token is now the base of the AppContainer worker and the fallback when no container starts (roadmap 6b done).
- `sig.rs` (`start_session`): a first worker start that fails makes the checker use the Low worker (no container: network and the user's files reachable), shown as `isolated: false`; after a container worker has passed hello and canary the checker never falls back. Upgrade: none.
- `sig.rs` / `sig/proc.rs`: all workers of one user share the one profile container `Uniinstaller.SigWorker` (a SID that was only derived does not start: 0x80070002), so a compromised worker can open another worker of the same user; only the pipe name, first instance, pid check and fail-closed keep checkers apart. Upgrade: per-worker SIDs if Windows ever accepts derived ones.
- `sig.rs` (`open_for_check`): a folder swapped for a junction after the walk is followed by Windows when the file is opened (caught after the fact by the final-path check); only a program already running as this user can win that race. Upgrade: none.
- `sig/proc.rs` (`ProfileLock`): a process of the same user holding the profile mutex delays the first worker start by 10 s, then the start goes on unlocked (display only). Upgrade: none needed.
- `src-tauri/nsis/hooks.nsh`: the profile is removed by the uninstaller (`--remove-sig-container`) but not by an update; a portable copy leaves it (a few registry keys and an empty folder). Upgrade: a "remove" item in settings.
- `sig.rs` (`user_distrusts`): the container cannot read the user's own Disallowed store, so the parent applies it by thumbprint; a user `Disallowed\CTLs` subkey forces the Low worker. Upgrade: parse the user CTL.
- `sig.rs`: a rare CA's root that Windows would download on first sight shows as `root` ("нет на этом компьютере"); upgrade: none while no network is the rule.
- `sig/verify.rs`: only the primary signature; nested signatures are not listed; upgrade: `WSS_VERIFY_SPECIFIC` per index.
- `sig/verify.rs`: PE files only through the in-box PE SIP; scripts, MSI, CAB and MSIX are not checked; upgrade: the SIP GUID per extension after a measurement.
- `sig/verify.rs`: catalog member hashes are SHA-256 only (0 SHA-1-only files in System32); upgrade: `catalog_with(h, "SHA1")` when a measurement shows some.
- `sig.rs` (`packaged`): files under `WindowsApps` are `unchecked/packaged`; upgrade: open them under `Program Files\WindowsApps` (ACL-protected) and check the package signature.
- `sig.rs` (`prepare`): app execution aliases and links (Scoop `current`, `All Users`) are `unchecked/link`; upgrade: resolve the alias or the junction target as who would.
- `sig.rs` (`Cache`): the cache lives for the window, on NTFS and ReFS only, keyed by volume serial, file id, size, last write and change time; a file rewritten with its times put back is shown from the cache on the Startup tab (who always checks fresh); upgrade: the file's USN.
- `sig.rs` (`Checker::check`): one worker per call, files one after another (cold pass of 123 files 1.1 s on this machine); upgrade: two workers past 3 s.
- `sig.rs` (`Limits`): 4 GiB per file, 5 s + 1 s per 64 MiB per file, a call deadline up to 5 minutes, 1,000 paths per call, 512 MiB per worker.
- `sig/verify.rs` (`microsoft`): "Microsoft" is the Microsoft root policy, either flag; WHQL-signed third-party drivers count as Microsoft.
- `sig/proc.rs`: the worker is created `DETACHED_PROCESS`, not `CREATE_NO_WINDOW` (the console host is a child process that the child policy refuses, 0xC0000142).
- `app.js` (`sysOdd`): for svchost services and rundll32 tasks the host is checked, not the DLL, so the system-row rule shows more rows; it is not a protection. The rule lives in the page; `uni startup` keeps `system` by place and `signer: null`.
- `app.js`: the uninstaller's signature is not on the program card (20 % of uninstallers are unsigned); upgrade: after the owner's decision.
- `sig.rs`: the lab proves the elevated parent only; the unelevated parent is covered by the host tests (`sig` tests run unelevated); no `pipe_peer_checked` test (the pid comparison is inline in `Worker::start`).
- `app.js` (`SIG_OFFLINE_BUILD`) and lab rule 37: the download of a missing Microsoft root by Windows was never seen in the guest even with the root, the cryptnet caches and `EncodedCtl` removed (the root came back with no request from the process), so the AuthRoot class is a known gap and the "no network" line claims revocation and issuer certificates only; upgrade: a control that fires on another build or machine.

## RedirectionGuard (docs/redirection-guard.md)
- `paths.rs` (`resolve_links`, `canonical`): a path behind a junction made without rights is resolved by reading the junction (FSCTL_GET_REPARSE_POINT, mount points only, at most 63 substitutions) and then canonicalised; a swap between the read and the use is not seen, and `is_canonical` still refuses a path with a link in it, so nothing destructive runs on the resolved path. Symlinks and other reparse tags are refused unmeasured; upgrade: measure a guarded read through a symlink and extend the resolver.
- `elevation.rs` (`redirection_guard`), `main.rs` (`--helper`): a build without the policy runs the helper unguarded (the handle-based moves still hold) and nothing tells the user; upgrade: report the state in `Hello` if a support case needs it.
- `main.rs`: a GUI started "Run as administrator" applies and restores without the guard, because every uninstaller and installer it starts would inherit it; upgrade: route an elevated window's destructive requests through the helper.
- `ops.rs` (`restart_allowed`): programs closed for a retry are not restarted in a guarded or elevated process (the Restart Manager starts them with the caller's token and policy); upgrade: let the GUI reopen them unelevated.
- The "cannot list" sites that only offer less keep their old answer (`force.rs` `top_exes` and `uninstallers_in`, `shortcuts::list_links`, `rm` blockers, the `scan.rs` folder reads, `trace::journal_ids`, `startup::read_changes`, the manager places): a refused listing gives fewer offers, never a removal; upgrade: show "cannot read" next to the card when a list was refused (the table in docs/redirection-guard.md names each site).
- `paths.rs` (`Look`): the lab and the tests may use the plain existence checks (a per-file `allow` of `clippy::disallowed_methods`); the production code may not (`clippy.toml`, the source scan `no_metadata_existence_idioms`), and only the table's `allow`ed sites keep one.

## Registry mentions (docs/mentions.md)
- `mentions.rs`: report only; nothing is selectable or removable; removal waits for the measuring protocol (docs/mentions.md) and the owner's word.
- `mentions.rs` (`Env.mention_roots`): the roots are HKCU, the user's classes, HKLM\SOFTWARE and two single SYSTEM keys (machine environment, AppCertDlls); not the rest of HKLM\SYSTEM (services, firewall, event sources have their own sections), not other users' hives, not `HKU\.DEFAULT`; links are never followed.
- `mentions.rs` (skip list): `Classes\Interface` (both views), SideBySide, Component Based Servicing and `AppModel\StateRepository` are not walked; in `Installer\UserData` only `Components` values count.
- `mentions.rs` (`Limits`): 20 s, 1,500,000 keys, depth 64, 64 KiB of data per value (the name is still matched), 3,000 rows per worker and in all, 20 unreadable keys listed, key paths at 1,000 characters.
- `mentions.rs`: matching is lexical (`who::names`): URL-encoding, escapes, relative paths, ASCII or compressed binary data and a folder followed by a space are missed.
- `mentions.rs` and `ops.rs` (`begin`): the path forms come from `begin`; an operation of an older build gets them only while the folder exists, a volume without 8.3 names has only the long form, a short form now taken by another folder is dropped and reported.
- `mentions.rs`: `%VAR%` expands with our own environment (32-bit keys through `references::wow32`); another user's variables are not known.
- `mentions.rs` (`for_op`): Store and MSIX packages and programs without a confirmed folder get no search.
- `mentions.rs`: the `windows` place list and the `other` vendor-name rule were seeded from one machine.
- `mentions.rs`: candidates and places are resolved to physical keys by `NtQueryKey` names before the walk; a key already gone falls back to the logical comparison with the HKCU views folded.
- `mentions.rs` and `main.rs` (`mentions_find`): the walk runs in the GUI process with its own token even when the scan ran in the helper (108 HKLM keys unreadable without rights on the measured machine); when that token is another administrator's the user roots are skipped and the report says so.
- `main.rs` (`MentionSlot`): every review walks again; only the last report per operation and plan is kept for the session.
- `main.rs` (`mentions_find`): a cancel that arrives before its find is a no-op; that walk runs until the next find for another key or the deadline and its answer is dropped by the page.
- `app.js` (`mentionsCard`): shown in the review only, not in the result and history views; no export in the GUI (the measuring protocol uses `uni mentions --csv`).

## Shared install logs (docs/shared-logs.md)

- `shared.rs` (`mismatch`): matching is exact after trim and lowercase: no Unicode normalisation, version ranges or renamed programs, so a log of an older or localised build is refused or stale.
- `shared.rs` (`rows_of`): only the current user's roots (Roaming, Local, `Local\Programs`, LocalLow, the user's Start menu, HKCU\Software) can be rows; ProgramData, Program Files and HKLM cannot be written in the file. Removal was rejected by the S0a measurement (median 1,016 rows per program without a time rule; 41 of 42 programs still above 3 with every rule) and is a future item that needs a new gate.
- `shared.rs` (`view`): no provenance and no signature, so the card is a report the reader must judge; our own trusted trace of the program hides the log; a protected-store operation shows no card in an elevated GUI (the store is read only under `ops::store_guard`).
- `shared.rs` (`list`): one log per program and version in the current user's folder, 200 files at most; the log of an uninstalled program stays until removed by hand.
- `shared.rs` (`export_preview`): the scrub marks the user name, the profile folder name, the computer name and `S-1-5-21-` only; nicknames and transliterations rely on the user's eyes in the dialog; more than 500 rows export nothing.
- `app.js` (`sharedCard`): the import button is in the preview only (an uninstalled program has no registry entry to match); the review of an operation shows the card only when a log is stored.

## Rights probe (docs/elevation.md, roadmap 14 U4)
- `paths.rs` (`delete_denied`): one DELETE open per offered path, so an oplock on the file may break for that instant (as `rm.rs` does when it moves the file); upgrade: a query-only access check if a program is seen to react.
- `scan.rs` (`make`): probed outside the user's profile only; a Controlled folder access folder added outside the profile could make a preview raise a toast and mark the row falsely; upgrade: check on a machine with it on (docs/manual-checks.md).
