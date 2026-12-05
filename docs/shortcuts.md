# Known shortcuts

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This is the list, grouped by area.
It was moved here unchanged from docs/architecture.md on 2026-11-27 (that file was at its size limit).

- Elevation (`elevation.rs`, `helper.rs`, `main.rs`): an elevated process works only on the protected store and treats user-store operations as read-only; the GUI never elevates itself, "Выдать права администратора" starts one elevated helper (the same exe with `--helper`) that serves the GUI over a named pipe. The trust root is the per-user install folder (same-user malware can elevate itself), upgrade to a per-machine install with Authenticode.
- Helper (docs/elevation.md shortcuts 13-20, one comment per item in the code): same account only, same-user code can drive a connected helper, a lost pending native result, the client-exe tree comes from the pipe client's image, one client per helper, no idle timeout, same exe instead of a separate crate, uninstallers that need admin but do not ask.
- Protected store (docs/elevation.md, one comment per item in the code): environment check of the six variables and the six Program Files names only (`store.rs`; the per-user names are not checked and machine-wide text is judged without them); 0.3.x elevated backups can be restored only by hand from `q` (`ops.rs`); operations made without rights cannot be continued with rights, use forced removal (`ops.rs`); an elevated process ignores journals made without rights (`ops.rs`); quarantined payloads keep their ACL (`ops.rs`, `paths.rs`); manifests are readable by their user (`store.rs`); the sandbox store has no DACL (`store.rs`); quarantine volume is the ProgramData volume for protected operations (`scan.rs`); restore creates missing folders by path (`paths.rs`); the owner of files is not checked.
- Debug builds (`ops.rs`): destructive operations refuse non-sandbox Env; intended, keep.
- Process tree (`native.rs`): 150 ms polling can miss a short-lived orphaned grandchild; job object in the helper.
- Waiting (`native.rs`, `ops.rs`): on timeout or "stop waiting" nothing is killed and scanning is allowed once the entry is gone; a batch queue stops there instead of starting the next uninstaller (`batch.rs`). Upgrade: a job object in the helper.
- Batch uninstall (`batch.rs`, `app.js`, one comment per item in the code): the numbered list is in docs/batch.md.
- Other users (`profiles.rs`, `env.rs`, one comment per item): report only; the list is in docs/profiles.md.
- References (`references.rs`, `scan.rs`, `app.js`, one comment per item): report only, except the handler shells below; the list is in docs/references.md.
- Handler shells (docs/handlers.md, one comment per item in `references.rs`, `safety.rs`, `scan.rs`, `ops.rs`): only handler shells are removable; both hives since 2026-12-04; shared Windows bases, SystemFileAssociations, `Directory\Background` and extension keys are no shape; a shell with another program's verb or other commands in the other root is blocked whole; only dangling commands are offered (a rescan offers the rest, a file-only forced target gets none); an existing shell of a removed item is left untouched at restore; compare then delete by name; the Explorer notification is not verified; a shell with a `ddeexec` verb is report only; the owner and user-dependent-text rules are for HKLM and the own root only; the GUI rights hint (`app.js` `needsRights`) does not mark admin-only folders under Program Files; the system environment is read once per process (`expand.rs`).
- Who references this file (`who.rs`, `app.js`, one comment per item): report only; the list is in docs/who-references.md.
- Registry backup (`registry.rs`): values, types, subkeys and view only; no ACLs.
- Registry restore (`ops.rs` `restore_registry`): a key whose parent is gone is recreated with its parents; only handler shells and values refuse to recreate what apply did not delete.
- Other volumes (`scan.rs`, `paths.rs`): leftovers on another drive than the data dir are shown as Blocked.
- Threaded walk (`paths.rs`): a tree over 500 entries with a read error, more entries than the limit or two uninstaller names is walked again sequentially (that order decides those results); make it order-exact if such trees are common.
- Aliased install dirs (`scan.rs`): 8.3, trailing-dot, junction or SUBST install paths are rejected.
- Shared references (`safety.rs`): registry text is matched as normalized text, so 8.3 and other alias spellings, folders reached through a junction or SUBST (anchors are canonical), comma-separated lists, a folder followed by arguments without a trailing backslash and unexpanded REG_MULTI_SZ items are missed; resolve each path-like token if a lab run or user report shows one slipping through.
- Shared containers (`scan.rs`): a key or settings folder shared with another app is blocked whole, so the target's own values and files inside it are not offered; add per-value and per-file candidates if lab recall asks for them.
- Shared apps without a folder (`scan.rs`): an app with no InstallLocation whose uninstaller and icon do not share a folder is not seen by the reference rule; a stale entry of an older version of the same product blocks the target's version-free settings (fail closed).
- Settings key case (`safety.rs`): `key_holding` compares with `RegPath::same` (ASCII case) and `below` (Unicode case), so non-ASCII names that differ only in case are not seen as equal; compare lowercased paths if one shows up.
- Install-dir leftovers are never preselected unless a trusted trace journal confirms them (`safety.rs`).
- Retention (`ops.rs`, docs/backups.md): backups go by hand per operation or at start-up after 90 days; only quarantine payloads and backups are deleted, manifests, plans, reports, batch records and trace journals never; add a size policy if disks fill up. The sweep runs on the process's own store only: backups made with rights are deleted only in a GUI started as administrator (upgrade: a sweep request through the helper after a grant). Age comes from the system clock: a clock behind when the record was saved, or ahead now, deletes early by that difference (records dated before 2026-11-01 and any future time never count; upgrade: a grace period with a notice, or a second time source).
- Backups (`ops.rs`, docs/backups.md): size from the scan; q checked by handle then removed by path; a purged record keeps the Windows Installer list; Broken operations are purged by hand.
- Locked files (`rm.rs`, `ops.rs`): who holds them and a confirmed close-and-retry are in docs/locked.md; its shortcut list is below.
- Scoring (`safety.rs`): weights and the DOC_EXT / DATA_DIR_NAMES lists are not calibrated.
- Reboot (`ops.rs`): "rebooted since" comes from uptime, see "Locked files and restarts" below.
- Concurrency (`ops.rs`, `native.rs`): `OP_LOCK` is per process; `ops::lock_op` adds a per-operation file lock (`operations\<op>\lock`, no sharing, waits 2 s, then `OP_BUSY`), so two windows or two helpers cannot save over each other's records of one operation. A window that holds an operation longer than 2 s (an uninstaller run, a Restart Manager shutdown) makes the other one answer `OP_BUSY` instead of waiting; upgrade: a wait with a cancel button if users hit it. Not serialised across processes: the start-up sweep's own rule (skipped while another process of the exe runs, found by image name, so a renamed copy is not seen and an instance started during the sweep still races) and batch records (one writer each); upgrade: a named mutex shared by every instance and the helper.
- Per-item restore (`ops.rs`, docs/restore.md, one comment per item in the code): needs cover containment only (folder, key) and uses cover service and task program files only; only path items of an interrupted restore are settled from the disk; a restored item is final for its operation; a holder of the operation lock for more than 2 s makes the other window answer `OP_BUSY`; the unbound restore-all stays for the lab and `Request::Restore`; a service restored while its program file is still in quarantine skips the owner check; every save rewrites the whole manifest.
- History (`ops.rs`): every manifest is read in full so that unreadable ones are listed as Broken; a light parse if History gets slow.
- Journal size (`ops.rs`): every save rewrites the whole manifest, plan and Windows Installer list included; keep the static plan in its own file if large applies get slow.
- Windows Installer evidence (`msi.rs`, `scan.rs`, `ops.rs`, one comment per item in the code): the list is in docs/msi.md; MSI apps with an empty InstallLocation are covered only through it.
- Icons (`icon.rs`): MSI `ProductIcon` is not read (5 of 16 visible MSI entries without DisplayIcon) and monochrome icons get the letter.
- Icon cache (`main.rs`): it lasts the session, an updated program shows its old icon until restart.
- WOW64 redirection (tests): only plumbing is tested because HKCU is not redirected. The lab's `msi-bare-x86` covers HKLM 32-bit removal and restore.
- Updater (`main.rs`, `release.yml`): no rollback; verified end to end 0.1.0 -> 0.1.1 only by hand (see `docs/development.md`).
- Secrets at rest (`ops.rs`): manifests hold registry backups in clear text.
- Signing key (docs): password next to the key; build scripts see both.
- Over-the-shoulder elevation (`env.rs`): a different admin account uses that account's own stores (its `%LOCALAPPDATA%` and its SID folder), history looks empty.
- Lab, UAC (`lab/`): the guest is a single elevated administrator with UAC off. `nsis-machine-svc` probes the protected store from an in-process medium-integrity, non-administrator token (rule 20) and restores through the helper from the same kind of client (rule 21); UAC prompts, consent, real split tokens, a real standard-user account, other accounts and other profiles are still not tested.
- Lab, installers: no Inno Setup app (ISCC is not installed); add `lab/apps/app.iss` when it is available without elevation. NSIS uninstallers are silent by design, add a wizard-clicking scenario if real wizard uninstallers misbehave.
- Lab, clicker (`lab/guest/clicker.ps1`): only IDYES (6) and the MSI confirmation Yes (3001) in msiexec `#32770` dialogs; add other ids or processes when a scenario needs them.
- Lab, inventory (`lab/guest/inventory.ps1`): scoped roots (plus `LocalLow`), depth-1 names for Classes and Services plus the full keys `.labsvc` and `LabSvcTool.File` and the full keys of third-party services (image under {PF}/{PF86}/{PD}, no `Windows*`/`Microsoft*` folder), tasks outside `\Microsoft` through the Task Scheduler API (XML hashed; the task files are not listed), size+mtime fingerprints; widen the roots or hash contents when a product change touches new places. `analyze.ps1` folds the 32-bit view of `...\CurrentVersion\App Paths` onto the 64-bit one because Windows mirrors it.
- Lab, metrics: recall and precision are reported, not gated; set thresholds after at least 3 stable full runs and recalibrate the `safety.rs` weights from that data.
- Lab, crash point (`uni-lab`): the kill is only "after the first quarantined path"; add a registry-phase kill if resume bugs show up there.
- Lab, cost: one fresh sandbox per scenario (about 30 s of boot each) and a full `_in` copy per run (delete old runs by hand with `cmd /c rmdir /s /q`); batch scenarios if full runs get too slow.
- Lab, payload: an inert `whoami.exe` copy that never runs, so there is no "app running during uninstall" case; the locked-file scenario `nsis-user` uses a window program (`lab/apps/lockholder.cs`) as the holder, a long-running payload is still not used.
- Lab, coverage: reboot, MSIX, drivers and update-over-previous are not exercised; two local accounts (one signed in, one signed out) are, in `other-users` only; add them with their stage-2/3 features.
- Lab, detection: sandbox detection uses `wsb list` plus the `WindowsSandbox`, `WindowsSandboxClient` and `WindowsSandboxRemoteSession` processes; switch to `wsb start`/`connect` with known ids if it proves unreliable.
- Lab, build: WiX 5 comes from nuget.org on the first build; vendor a pinned copy if the lab must build offline.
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
- Hidden entries (`inventory.rs`): only `SystemComponent` entries are listed as hidden; nameless entries, updates (`ReleaseType`) and `ParentKeyName` children stay
  invisible and are not other apps either (none of the last two on the owner's machine, 2026-11-18); list them if unwanted software is seen hiding that way.
- Hidden twins (`inventory.rs`): a hidden twin of a listed program is dropped, not merged as a source; once the program is gone a leftover twin counts as
  another app and rejects the shared folder (fail closed). Merge it if such twins show up as leftovers.
- Hidden confirmation (`ops.rs`): every hidden entry gets the same single confirmation, no publisher or bundle check (runtimes, Burn packages, the WebView2
  Runtime); add per-kind warnings if users remove runtimes by mistake.
- Forced removal (`force.rs`, one comment per item in the code):
  1. No window picking ("Hunter mode"): a WebView cannot be a drag target over other windows; pick the exe instead, add a picker with a native overlay.
  2. Uninstallers are found only by `unins*` names directly in the folder; deeper folders and other names (`remove.exe`, `setup.exe /uninstall`) are missed, widen this if users report misses.
  3. A folder inside a listed program's folder is refused (`ListedHow::Inside`): plugins and mods dropped into a host cannot be forced.
  4. Unlisted Uninstall keys whose uninstaller is gone are ignored; adopt them as the target's own entry if they show up as leftovers.
  5. Services (including svchost `ServiceDll` services and drivers) refuse the pick; scheduled tasks are not checked, the scan offers them instead (never Safe, never preselected).
  6. The MSI component scan reads every component key on each check; cache it per session if it gets slow.
  7. Version info uses the first translation only; the main exe is the single exe in the folder or the one whose stem equals the folder's name.
  8. The identity check runs at begin; a program installed later around the folder is seen only by the usual scan and apply blocks.
  9. File-only identity has no neighbouring files; references are matched to the exact file only.
  10. A forced folder on another drive: every file candidate is Blocked `OtherVolume` (the existing shortcut above), and most portable programs on the owner's machine are on `D:`.
  11. The name rule runs at begin only; the GUI hint is static and the review strip says when name search was skipped.
  12. A listed program that owns the pick through none of its folder, its MSI components or a same-named shortcut is not seen.
  13. TrustedInstaller is checked on the pick and its folder only; SYSTEM-owned tool folders such as `C:\Program Files\MSBuild` pass; an unreadable owner refuses.
  14. The upward MSI rule claims a whole folder for one file (fail closed).
  15. An exe widens to its folder only with no other exe or the same ProductName; otherwise file-only, and outside the zones the file itself is then Blocked `OutsideAllowedZone`.
  16. Shortcuts are resolved by the file dialog only; core accepts an `.exe` or a folder.
  17. The clean-exit gate sees only the launcher's exit code (an NSIS uninstaller copies itself and the launcher exits 0).
  18. Lab, `force-*`: the 1-to-5 comparison of an `expect_force` scenario skips folders the inventory could not read; the real data shapes of the SCM and Windows Installer checks are proven by `force-service` and `force-msi-bare` only for one product each.
  19. `app.js` `outcome-force`: the removal-by-path screen shows the install folder from the uninstall entry only as a hint; the core picks the path through its own file dialog, so it cannot be prefilled. Upgrade: a core command that takes a path.
- Services and tasks (`sysobj.rs`, `scan.rs`, `ops.rs`, one comment per item in the code, details in docs/services.md):
  1. Detection is by reference only (image, `ServiceDll` or an exec action into the confirmed folder or picked file): no trace evidence (services and tasks are not captured), no name match, and an app without a confirmed folder gets none. Add a trace capture of service names and task paths when the budget allows.
  2. Never preselected (`default_selected`); the tier comes from the uncalibrated weights (65 Review, 80 Safe when the program is gone). Revisit with lab statistics.
  3. Any dependent blocks, including one of the same program and a group dependency; remove the program that owns the dependent first. After a first apply the operation offers no rescan.
  4. The stop waits 30 s with no stop button and never kills; services are not registered with the Restart Manager, so a service that does not stop ends Locked and can be retried by hand or after a restart (docs/locked.md). Add a "stop waiting" button.
  5. A service the SCM only marked for deletion ends `Removed` with a detail; there is no per-item PendingReboot status.
  6. Restore sets only the `CreateServiceW` fields and delayed start through the API; the other values (description, failure actions, triggers, parameters, security descriptor) are written into the key and apply at the latest after a restart. Account passwords are not restored.
  7. Tasks with a stored password cannot be recreated, and a task's security descriptor is not backed up.
  8. Emptied task folders, the `TaskCache` tree entry and the svchost group list entries stay.
  9. Non-exec task actions are not matched, and a task that has one is Unsupported. The working directory is not matched.
  10. Indirect display names show the key name.
  11. Non-elevated, a service with an unreadable `Security` subkey is Unverifiable (9 of 38 third-party services on the owner's machine) and tasks the user cannot read are not seen. The fix is to restart as administrator before removing anything; an operation made without rights cannot be continued with rights, and after a first apply the operation offers no rescan.
  12. Drivers and per-user services are report-only.
  13. Backups made with rights live in the protected store (docs/elevation.md): an elevated process restores only from there, so a tampered user-store manifest cannot make it create a LocalSystem service or a SYSTEM task; a 0.3.x operation in the user store is read-only when elevated.
  14. A per-user `%VAR%` in a task of a principal that is not the current user is not expanded, so that task is not found; machine-wide text is expanded in the system environment and a task by its principal (closed 2026-12-04, `sysobj.rs`, `expand.rs`); report records still use the process environment (`references.rs`).
  15. A recreated service or task that differs from its backup ends Conflict although it exists again.
  16. Each scan enumerates all services and tasks once; cache per session if previews get slow (111 s for 282 programs in a debug build).
  17. Lab: a running service, a custom security descriptor and password tasks are not exercised (the payload is not a service binary).
  18. The "outside the program's folder" rule checks Program Files roots only and fails closed: the program's own second folder (its x86 half, the vendor's Common Files) blocks too; widen `own` to the program's other registered folders if users report blocked services of their own program.
  19. An existing program whose owner cannot be read blocks the service (fail closed); measure on real data before relaxing.
- Locked files and restarts (`rm.rs`, `ops.rs`, `sysobj.rs`, `main.rs`, `app.js`, `lab/`, one comment per item in the code, details in docs/locked.md):
  1. `rm::held`: the probe opens for DELETE (with no sharing inside a folder item). For that instant another program's open can fail with 32 and an oplock can break; a handle opened only for attributes is not seen. Upgrade: per-file attribution in the stage-2 helper.
  2. `rm::holders`: folders are never registered (`RmGetList` fails with 5). A folder held as a current folder or by a watcher is reported only as "a folder is open", without a name. Upgrade: handle enumeration in the helper.
  3. `rm::MAX_FILES` / `MAX_PROBE`: 64 files asked about, 20,000 entries probed per item.
  4. `ops::holders_of`: one Restart Manager query per item (about 0.5 s per held file, about 240 ms per registered file under Program Files). Upgrade: batch the queries.
  5. `sysobj` STOP_WAIT: services are not registered with the Restart Manager; a service that did not stop stays Locked, with the restart reminder.
  6. `rm::block`: only window programs are closed. Refused: console programs (RM would send Ctrl+C to every program in that console and attach to it from inside our process), services, Explorer, critical, unknown-type, elevated or other-session holders, any WebView2 process, and the recorded uninstaller.
  7. `ops::close_and_retry`: `RmShutdown` waits as long as the Restart Manager does; there is no cancel button. Upgrade: `RmCancelCurrentTask`.
  8. `main.rs` `HolderSlot`: the close needs the PIDs the modal showed to equal the last stored list.
  9. `ops::close_and_retry`: `RmRestart` restarts only programs registered for restart, and closing is not journalled: a crash between the shutdown and the restart leaves the programs closed.
  10. `app.js` `scanLabel`: an item that ends `Changed` after a close needs a rescan by hand.
  11. `ops::boot_ms`: restarts are detected from uptime, so a shutdown with Fast Startup is not a restart. Upgrade: `PrefetchParameters\BootId`, once it is measured to change on hybrid boots.
  12. `ops::mark_native_reboot`: operations from older builds have no marker and never show the banner; open them from History.
  13. `ops::remind_after_reboot`: no boot-time moves (`MoveFileEx` DELAY_UNTIL_REBOOT) and no RunOnce key. The user starts Uniinstaller after the restart and the banner offers to continue.
  14. `lab/guest/run.ps1`: one window holder plus one bystander in `nsis-user`. The console refusal is covered only by the fixture. Explorer, services, elevated holders, a refusing app and a real restart are not exercised.
- Window (`src-tauri/src/main.rs`, `tauri-plugin-window-state`): the custom maximize button has no Snap Layouts flyout (Windows draws it only for the native button). Upgrade: when Tauri exposes `HTMAXBUTTON` hit-testing for undecorated windows. The saved state covers size, position and the maximized flag only; a window restored onto a monitor that is gone is moved by the plugin to a visible place, not verified here.
- Mica backdrop (`main.rs` setup, `app.js` `applyBackdrop`, `styles.css` `html.mica`): the text contrast over Mica is not measured (it depends on the wallpaper); the backdrop is on only while the app theme equals the system theme (the material follows the system), so a manual opposite theme is solid. The Windows setting "Transparency effects" is read through `prefers-reduced-transparency` of WebView2, not through the system API; with it off, DWM draws a solid fallback, which was not checked here. Upgrade: a Tauri command that switches the effect to Mica Dark or Mica Light with the app theme, and reads the system setting.
- Lab, analyzer: `analyze.ps1` has no unit tests; its rules are checked against the scenario verdicts, add a synthetic-run self-test if the rules change often.
- Store and MSIX apps (`msix.rs`, `inventory.rs`, one comment per item in the code, details in docs/store-apps.md):
  - `NonRemovable` is not in WinRT: such packages are listed and their removal fails with Windows' text. Upgrade: if users meet it often.
  - Only the current user's packages are listed. Upgrade: with other users' packages (roadmap 11).
  - Dependencies and the App Installer source are read for one package (card, `find_app`), not for the list; dependents are computed when a removal is confirmed. Upgrade: if the list needs them.
  - The package read runs after the registry read, then the list is sorted again (190 ms warm, release). Upgrade: two threads if the list gets slower.
  - Package logos are PNG files inside the package only (the plain or the first scale-qualified file); another format or a missing file keeps the letter tile. Upgrade: render other formats.
  - Package sizes are lazy (one call after each load of the list): a sort by size puts packages with an unknown size last until it arrives. Upgrade: none needed unless the call gets slow.
  - Every scan (preview, search for leftovers) reads the whole package list again, about 180 ms warm in a release build; nothing is cached across scans. Upgrade: cache it for the length of a batch or an apply.
  - Not scanned (Windows owns them and removes them with the package): Start and taskbar pins, execution aliases, AppX ProgIDs and protocols, AppContainer firewall rules, packaged services and tasks. A package's shortcut is found by the family name only. Upgrade: read the Start layout if users report leftover pins.
  - The data folder is the only package place offered; `MutablePath` (ModifiableWindowsApps) is report only. Upgrade: if a lab run shows Windows leaving it.
  - A package removal this process did not record is treated as possibly still running for 15 minutes after `removal_started`, so its kept data is not rolled back sooner (`package.rs`). Upgrade: drop the floor if lab rule 26g shows `Servicing` alone tells.
  - The helper waits 15 minutes for a package removal and the client cannot stop it (`helper.rs`). Upgrade: a stop request on the pipe.
  - The start-up sweep of unsettled package removals reads the own store only; a protected one waits for the helper and for the card to be opened, its data safe in the backup (`main.rs`). Upgrade: a sweep through the helper.
  - `backup_bytes` does not count the fresh folder a package swap moved aside (`ops.rs`). Upgrade: walk `q`.
  - Bundles are removed by the main package's full name; not lab-proven (`msix.rs`). Upgrade: a bundle lab package.
  - The GUI repeats `ops::is_unsettled` to disable the purge item (the core still refuses); the App Installer source of a package is plain text with a copy button, never opened; dependents in the dialog come from the listed packages only (`app.js`). Upgrade: the core sends the flag; `AddPackageByAppInstallerFileAsync` after a confirmation; a lab package with an optional package.
