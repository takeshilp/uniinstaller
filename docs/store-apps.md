# Store and MSIX apps (roadmap row 3a)

Packages (Microsoft Store apps, sideloaded MSIX, development-mode packages) are a second program source next to the Uninstall keys: listed,
carded, removed through Windows, and their leftovers outside the package found and restorable. Module `crates/core/src/msix.rs` (named `msix`
because `store.rs` is the protected store); tests `crates/core/tests/msix.rs`. Never remove, stage, register or provision a package on the real
system from an agent: every write path runs only against the registry stand-in (`UNIINSTALLER_SANDBOX`) or inside Windows Sandbox (lab).

## Facts and guesses
Verified in the `windows` 0.62 crate source (2026-12-04): `PackageManager::{FindPackagesByUserSecurityIdWithPackageTypes,
FindPackagesByUserSecurityIdPackageFamilyName, RemovePackageWithOptionsAsync, RegisterPackageByFullNameAsync, IsPackageRemovalPending, FindUsers}`,
`RemovalOptions::{PreserveApplicationData, PreserveRoamableApplicationData, RemoveForAllUsers}`, `Package::{Id, DisplayName, PublisherDisplayName,
InstalledPath, MutablePath, EffectiveExternalPath, InstalledDate, IsFramework, IsResourcePackage, IsBundle, IsOptional, IsStub, IsDevelopmentMode,
SignatureKind, Status, Logo, Dependencies, GetAppListEntries, GetAppInstallerInfo}`. `NonRemovable` does not exist in WinRT (the PowerShell `Get-AppxPackage` has it; see D3 for the warning).
Documented: `PreserveApplicationData` only for development-mode packages; `RemoveForAllUsers` (1809+); `ms-windows-store://pdp/?PFN=`;
AppData and HKCU writes of packaged desktop apps are virtualized into the package's data folder.
Guesses, each settled by a check (written down here when it is): sideloading a guest-trusted package works in Windows Sandbox (lab
`msix-user`); `RemovePackage` behaves when the data folder is gone (lab rule 26c, the D5 gate); `Status().Servicing()` is true while our removal
runs (lab rule 26g); "staged" = `<InstalledPath>\AppxManifest.xml` exists and is readable (lab rule 26e).

## Decisions
- D1. Packages are a second program source behind the same `InstalledApp`: `InstalledApp.package: Option<PackageInfo>`, normally `msix:<PackageFamilyName>`.
  [Side-by-side frameworks](store-frameworks.md) use the full package name for read-only inspection. Operations always require a family.
  `ops::is_package_op(op)` is derived from the id, not from `app.package`, so an operation re-saved by an older build (which drops the field) is still
  recognised. Rejected: a separate type with its own screens.
- D2. `inventory::list_apps` = registry programs plus packages; `inventory::list_programs` is the registry-only reader, used by `profiles` (another
  user's hive), `trace` (trace linking) and `force`. `find_app("msix:<family>")` reads only that family; a registry id never reads packages, so
  `describe` and `begin` of a Win32 program cost nothing new. A package read that fails still returns the other programs.
  `inventory::list_with_status` returns both the rows and the package error from that read. `inventory::list_apps` keeps its rows-only contract.
  Ownership checks continue to read the current package state independently.
- D3. Hidden and blocked kinds (first match wins): resource package and bundle record: not listed, not counted. Invalid identity: not listed, counted
  (the real check says 0). `SignatureKind::System`: hidden `systemPackage`, blocked `PKG_SYSTEM`. `IsFramework`: hidden `framework`, blocked
  `PKG_FRAMEWORK`. Sparse (`EffectiveExternalPath` set): hidden `sparse`; blocked `PKG_OWNED:<owner or folder>` while the external folder exists, after
  the hidden confirmation once it is gone. `IsOptional`, `IsStub`, no app list entry: hidden `optional`, `stub`, `noAppEntry`, after the hidden
  confirmation. A servicing package is blocked `PKG_SERVICING`. A package with another failing status is visible with a warn pill and removable;
  development mode is visible with a pill. A blocked kind is a `launch_error` code from `describe`, enforced again in `begin`.
  Non-removable packages (roadmap 14 round 3, U3): Windows refuses to remove packages it marks `NonRemovable` (here `Microsoft.SecHealthUI` and `Microsoft.DesktopAppInstaller`,
  both Store-signed; the System-signed ones are blocked above). `msix::likely_non_removable` (the two names, publisher id `8wekyb3d8bbwe`) sets `AppDetails.pkg_non_removable`
  (JSON `pkgNonRemovable`, absent when false, display only, never stored in a manifest, in `uni show --json`): a warning on the card and in the removal dialog, never a
  block; the attempt stays allowed and Windows' own text shows after a failure. The measurer is two-sided: `real_system_packages` compares Windows' `NonRemovable`
  families (not frameworks) with the Store-signed families we warn about and prints both differences (both empty on build 26300), and the lab's rule 41 prints the
  same two lists as a RISK (docs/lab-scenarios-managers.md). The guest runs the host's build, so the lab shows drift when the owner's Windows build changes, not on other builds.
- D4 to D14: see "Next slices" until the slice that implements them writes its section here.

## Data model (S1)
All additions are `serde(default, skip_serializing_if = ...)`: manifests of registry programs stay byte-identical (test
`registry_manifests_stay_byte_identical`), `SCHEMA` stays 2. `InstalledApp.package` (`PackageInfo`, `PackageSignature` with `#[serde(other)] unknown`),
`HiddenReason` gains `framework, systemPackage, optional, stub, sparse, noAppEntry`, `Launch.package_full_name` (JSON `packageFullName`: the version the
user saw; `describe` fills it). Downgrade: an older build drops `app.package` and `launch.packageFullName` at its next save and lists an operation with
a new `HiddenReason` as `Broken`; do not open, rescan, restore or purge a package operation in an older build.

## Read side (`msix.rs`)
- Identities are validated wherever a name becomes a path, a URI or an API argument: `valid_family` (`^[A-Za-z0-9.-]{3,50}_[0-9a-hjkmnp-tv-z]{13}$`, no
  `..`), `parse_full_name` (five `_` parts, `\d+(\.\d+){3}`, a known architecture, resource id `[A-Za-z0-9.~-]*`, at most 200 characters).
- Every WinRT call runs on a worker thread of the multithreaded apartment (`on_mta_while`, `RoInitialize(RO_INIT_MULTITHREADED)`), never on the caller's
  STA (`ComGuard`, the scan thread).
- One validator (`to_app`) serves the live reader and the stand-in: both produce a `Raw`. A package with an unusable identity is dropped and counted
  (`PackageRead.dropped`); paths with `..` or not absolute are dropped; text loses control characters; the App Installer URI is kept only up to
  2048 characters and is untrusted text.
- Stand-in (`Env.packages`, `HKCU\Software\uniinstaller-tests\<tag>\Packages\<full name>` in a sandbox, `None` on the real system): a sandbox without
  it, or it without a sandbox, is an error before any real API is reached. `sandbox::seed_packages(env)` seeds it on request only (like `seed_who`);
  `uni sandbox-seed` calls it. Seeded: "Sandbox Store Notes" (Store-signed, data folder `Packages\<family>\LocalState\notes.txt`, a settings folder
  `<LocalAppData>\Sandbox Store Notes`, a `HKCU\Software\Sandbox Store Vendor\Sandbox Store Notes` key), "Sandbox Runtime" (framework), a system
  package and a sparse package whose external folder is the seeded "Sandbox Notes" folder.
- `Folders.packages_data` is `%LOCALAPPDATA%\Packages` only when its canonical form lies inside `Folders.profile`; `Folders.mutable_apps`
  (`ModifiableWindowsApps`) is a protected root.
- `msix::running` (Toolhelp plus `GetPackageFamilyName` per process, unopenable processes skipped and counted), `registered`, `servicing`,
  `other_users` (`FindUsers`, only when it can be read), `owner_of(path)` (install folder or data folder), `block_code` (D3).

## Working on it (CLI, stand-in, real checks)
docs/development.md is past its size limit, so the package notes live here.
- `uni list` prints a trailing `msix` column for packages (after `hidden` when both apply) and counts them on stderr; `uni list --json` carries
  `package`; `uni show msix:<family>` and `uni plan msix:<family>` are read only. `uni sandbox-seed` seeds the package stand-ins too
  (`sandbox::seed_packages`), so the GUI walk (`npm run tauri dev` with `UNIINSTALLER_SANDBOX`) has packages.
- Tests of package code use `sandbox::seed_packages(&f.env)` on a `Fixture` (it is not part of `seed`, so tests that count what `seed` made never see
  packages). Real machine, read only: `cargo test --release -p uni-core --test real_system real_system_packages -- --ignored --nocapture`.
- The lab needs the Windows SDK (`makeappx.exe`, `signtool.exe` under `Windows Kits\10\bin\*\x64`) for the `msix-user` scenario (S6).

## Ownership read

As of 2026-12-17 the list and the set of other programs each enumerate the current user's packages afresh.
Up to eight workers in the MTA claim one package and its output slot at a time. Property reads take place
outside the lock. The input order survives, including when display names compare equal. A failed worker
fails the read, so `ops::others` still marks incomplete plans and clears preselection.

`Fields::Ownership` is private to the ownership checks. It omits `GetAppListEntries`, the logo and
installation date. These determine presentation and the `NoAppEntry` hint. A package with no app entry
still owns its folders. Identity validation, publisher and display names, all locations, status, signatures,
the framework exclusion and the sparse-package test use the same code. The stand-in drops the same fields.
The program list and package card keep their own field sets. See [measurements](research-results.md#fresh-package-and-shortcut-reads).

## Parallel program list

The caller reads the uninstall registry while the existing WinRT worker enumerates packages. Joining the
worker before merging preserves source precedence, including ties. Provisioning, Scoop, Chocolatey and the
final sort run in the same order as before. Fixtures still read their stand-in serially. Worker failure
returns the desktop rows and a package error. No caller borrows another request's package list.

Read-only comparison on 2026-12-17, release build on one machine. Two runs each compare 11 pairs per mode.
Each pair alternates which implementation goes first for that mode. The full serialized results matched
byte for byte in all 44 pairs. Timings below omit the first pair per mode in each run, include merging and
sorting, and exclude process startup, serialization, icons and lazy sizes.

| Mode | Rows | Serial medians (ms) | Parallel medians (ms) | Faster pairs |
|---|---:|---:|---:|---:|
| Visible | 156 | 183 / 188 | 173 / 171 | 18 of 20 |
| Include hidden | 491 | 195 / 192 | 172 / 174 | 19 of 20 |

Run `cargo test --locked --release -p uni-core --lib inventory::tests::real_inventory_source_timing -- --ignored --nocapture --exact`.
Only timings and counts are printed. A concurrent install can invalidate a pair. For a separate process
after reboot, use the [CLI protocol](research-results.md#first-and-repeat-preview-timings).

## Measurements (owner's machine, 2026-12-04, `real_system_packages`)
- 141 packages of the current user listed (Main, Framework, Optional), 0 with an unusable identity (31 visible; hidden: 34 framework, 44 systemPackage,
  25 noAppEntry, 6 sparse, 1 stub; signatures: 81 Store, 44 System, 16 Developer; 1 with a status problem). `Folders.packages_data` is inside the profile.
- The package read, first version (every property of every package, one thread): 1.7 s in a release build (displayName 260 ms, GetAppListEntries
  460 ms, Dependencies 460 ms, GetAppInstallerInfo 160 ms, InstalledDate 180 ms, flags 110 ms, logo 60 ms), far over the 300 ms budget. Now: dependencies
  and the installer URI only for one package (`find_app`), app entries only for packages not hidden for another reason, the rest read by 8 worker threads
  of the MTA: 264 ms cold, 190 ms warm (release); `find_app` of one family 10 ms. `list_programs` 293 entries 227 ms. The manifest fallback of the plan
  (`AppListEntry="none"`) was not needed.
- 31 of 31 visible packages report a `StoreLogo.png`-style logo that exists on disk. 9 of the 31 run now; the processes carry the family (also
  `RuntimeBroker.exe` and `backgroundTaskHost.exe` of UWP apps, which Windows counts to the app), 250 ms for all 31 in one pass (Toolhelp snapshot per call).

## GUI read side (S3)
- The list shows packages with a Store tile (the package's own PNG logo through `app_icon`, a letter tile when there is none), a `Store` pill, and a
  source menu (one Tab stop, arrows and Home/End with wrap). The active filter remains available when the last matching row disappears.
- The GUI's `list_apps` returns `{apps, packagesError}` together. A failed package read shows a warning with the Windows message behind
  «Подробнее» and a retry that refreshes the entire list. Each new refresh supersedes older lists, unreadable-entry markers and size replies.
  The native icon and size lookup also ignores older list completions.
- `package_sizes` runs lazily for unknown sizes only. A size is reusable for the same family, full package name and installation path.
  An update or a move requests it again and retires the old card. Unknown sizes sort last. `package_running` and `package_data` serve the card.
- Verified in the headless harness (dark, light, high contrast, 900x620) with mock states. Self-tests include `pkgkeyssb` and
  [`pkgrefreshsb`](bugs-ui.md#store-refresh-and-missing-source-filter-2026-12-17).
  The private-use glyphs of `ui/app.js` and `ui/strings.js` were compared with the base commit: identical.

## Safety and scan (S4)
- `Group::Package` (JSON `package`, appended last): the exact data folder `%LOCALAPPDATA%\Packages\<family of the target>`, ticked like every unblocked row (D1)
  (`default_selected`). `safety::protected_reason` lifts exactly one tree for it (rules in docs/safety.md); `scan::eval_path` allows only the target's
  own family and adds `AppStillInstalled` while the family is registered (test `package_scan_offers_settings_shortcut_and_data_folder`; a registry
  program or another family gets `ProtectedPath`, test `win32_app_never_gets_a_package_group_candidate`, unit test
  `package_group_lifts_only_the_exact_data_folder`).
- Reference root (`scan::package_root`) = `installed_path` unless development mode. `scan` takes it as a folder like a confirmed install folder for
  shortcuts (C), Run and App Paths values (D), services and tasks (H), references and handler shells (K, K2) and passes it to `evaluate` as
  `Ctx.ref_dir`; it is never an install dir: it is no zone, no removal anchor, and section A never runs. The scan for a package adds section P: the
  shortcuts that open its app by name and its data folder. `shortcuts::aumid` reads the ID list's parsing name (`SHGetNameFromIDList`) or, for a
  hand-made link, the `shell:AppsFolder\...` argument of an `explorer.exe` link; `shortcuts::aumid_parts` validates `<family>!<app>`. `eval_path` blocks an
  AUMID shortcut of another family (`SharedWithOtherApp`) and an unreadable name (`Unverifiable`). Feature added to `windows`: `Win32_UI_Shell_Common`.
- `ops::others` returns `(Vec, Option<String>)`: registry programs plus every package except frameworks and the target's own sparse identity
  (external folder equal to or inside the target's install or derived folder, `scan::own_folder`), and the error text of a failed package read.
  `ops::preview` and `scan_leftovers` store it in `Plan.packages_unread` and clear every `selected`; apply ignores it (blocks only add).
  `anchors_of` adds a package's installed folder to the other apps' folders (the external folder of a sparse package is not an anchor: it can be a broad folder).
  Tests `others_include_packages`, `own_sparse_package_is_not_another_app`, `packages_unread_scans_without_them`.
- `ops::is_package_op(op)` is derived from the id; `restore_group` returns `Group::Package` for a package operation's data folder, with or without a candidate.
- Measured effect on the owner's machine (2026-12-05, `real_system_preview_dump` with `UNI_PREVIEW_HIDDEN=1`, 293 programs, release, read only): the dump
  before S4 and after S4 (packages as other apps, 141 packages read for each of the 293 previews) are identical: 3133 lines, no candidate, tier,
  score, preselection or block changed, so no clearly false block (Q7). The previews took 137 s instead of 85 s, about 180 ms more per scan: the package
  read, once per scan (shortcut in docs/shortcuts-scan.md, "Store and MSIX apps").
- Prove by breaking (done): dropping the sparse exclusion fails `own_sparse_package_is_not_another_app`; lifting the tree for any group fails the unit test.

## The operation (S5)
Code: `crates/core/src/ops/package.rs` (a child module of `ops`, shares its store, lock and item journal), the write side of `msix.rs`
(`remove`, `register`, `PackageOutcome`, `IN_FLIGHT`). Tests `crates/core/tests/msix_ops.rs` (16), `helper.rs::remove_package_through_the_pipe`, unit tests
`ops::tests::package_status_rows` and `unsettled_is_the_kept_data_with_an_open_outcome`.
- One call, one lock, one process (D11): `ops::run_native` of a package operation and the public `remove_package` run `package::remove_locked` (the lock is
  taken once; `Request::Native` and `record_native` refuse a package operation, so no client's word becomes the record). Order: version bound
  (`PKG_CHANGED`), not servicing, not running (`PKG_RUNNING`) -> keep the data folder (journal line `InProgress` first, the folder moved into the
  operation's own backup by handle, then `Removed` with its size; any refusal is `PKG_KEEP_FAILED` and nothing moved) -> `RunOptions.after_keep` (lab and tests
  only) -> the running check again: a hit refuses with `PKG_RUNNING` and removes nothing, and the data goes back at once only when no process of the app runs (it
  usually does, so it waits in the backup and the operation is unsettled until reconcile can put it back; plan 8.1 said "rolls back", 8.3 forbids rolling back
  under a running app, the safer rule won) -> `removal_started` saved -> `msix::remove` -> `NativeRun` with `PackageRun`, `entry_after` from the live registration. Still
  registered and Windows done: the data goes back at once (rollback). Stopped or timed out while Windows may still be removing: the data stays in the
  backup and the operation is unsettled.
- `msix::remove` waits on the calling thread, polling `opts.poll`, honours `opts.stop` and `opts.timeout` (nothing is cancelled: the deployment goes on
  and the family stays in `IN_FLIGHT`, so no second removal, no rollback and no restore of that family starts meanwhile) and reports the percent through
  `opts.on_progress`. The deployment runs on an MTA worker. `RunOptions.keep_data` (default true) is the user's choice; the helper uses a 15 minute timeout.
- Statuses (`overall_status`, `package::package_status`, before `restore_done`): P1 registered after the run -> `Failed` ("the app is still
  installed" or `PKG_DATA_RETURNED`; `Running` when stopped or timed out), P2 mark saved and no run -> `Running`, P3 `pending` -> `PendingReboot`, P4 gone and
  not yet scanned -> `AwaitingReview` (the kept data item alone does not complete the operation).
- Unsettled (`ops::is_unsettled`, pure): a kept data item still `Removed` with no restore while `entry_after` is not `Gone`. Purge and retention refuse it
  (`PKG_UNSETTLED`); `ops::reconcile_package` / `reconcile_all` settle it from the live registration: gone -> `PackageRun.interrupted`, `Gone`;
  registered -> rollback, but not within 15 minutes of `removal_started` (a removal this process did not see finish may still run; lab rule 26g decides
  whether `Servicing` alone could tell) and never while servicing, in flight, or an app process runs. A journal line whose move never happened is dropped.
  `scan_leftovers` reconciles first. `reconcile_all` is the start-up sweep (own store).
- Restore of the data item (`restore_data_item`): only into a registered family that is not servicing, not in flight and not running. Not registered: `restore`
  (all) leaves the item open (it is skipped before anything is saved) and `restore_items` of it refuses the whole call with `PKG_DATA_WAITS`. A folder already there
  is swapped, never overwritten or deleted: its name is saved in `ItemRecord.displaced` first, it is moved into the backup, then the kept folder moves back
  (`PKG_SWAPPED`); a failure of either move puts the fresh folder back and ends `Conflict` (`PKG_ROLLBACK_CONFLICT`). Purge deletes `displaced` with the rest.
- `ops::reinstall_package(op, with_data)`: only while Windows still stores the package (`msix::staged`: `AppxManifest.xml` readable in the installed folder)
  and the family is not registered: `msix::register`, then the data restore above. Never called "restore". Without a stored copy: `NOT_STORED`.
  Pulled into S5 from S7 because the lab's `reinstall` step needs it; the GUI comes in S7.
- Helper (`PROTO` stays 1, `deny_unknown_fields`): `RemovePackage { opId, keepData }`, `Reconcile { opId }`, `Reinstall { opId, withData }`: ids and a flag, no
  path, URI or family. A same-user client can make the helper remove the current user's package of an operation the helper began, move that user's own
  data folder of it, or register a package Windows still stores; nothing else. Tauri: `uninstall(.., keep_data)` routes a package to the helper's
  `RemovePackage` when connected, `packages_reconcile` (sweep), `package_reconcile`, `package_reinstall`.
- uni-lab: `remove-package <op> [--no-keep-data] [--crash-after-keep]` (exit 99 as soon as the data is in the backup), `reconcile`, `reinstall [--with-data]`,
  `pkg-state <family>`; `helper-client` kinds `remove-package`, `remove-package-nokeep`, `reconcile`, `reinstall`, `reinstall-data`.
- Prove by breaking (done, each fails a test): `PKG_CHANGED` check (`version_change_is_refused`), the rollback (`removal_failure_rolls_back`), the P1
  order (`package_status_rows`), the unsettled purge refusal (`stop_waiting_leaves_it_unsettled`), the running check after the move
  (`running_after_the_move_refuses_and_reconcile_puts_the_data_back`, through `after_keep`).
- Test isolation: the in-flight set is per family name for the whole process and every fixture has the same family, so `msix_ops.rs` tests that remove a
  package take a per-thread turn (`Turn`).

## Shortcuts
Listed in docs/shortcuts-scan.md under "Store and MSIX apps".

## GUI removal and reinstall (S7)
- The card button "Удалить приложение" is enabled (not while the card says the app runs). The dialog names the full package name, says that Windows
  removes it and that Uniinstaller then looks for leftovers outside the package, and offers "keep the data in the backup (size)", checked by default.
  Clearing it shows a warning (the data goes with the package). After a refused keep (`PKG_KEEP_FAILED`, nothing moved) the next dialog on that card
  says the data cannot be kept and needs "Понимаю: данные будут удалены без копии" before the button works. A hidden component keeps its confirmation.
  Packages that depend on this one (`dependsOn` of the listed packages) are named. `keepData` goes to `uninstall` for packages only.
- Running: a determinate bar from the `package-progress` event when this process runs the removal (local route), an indeterminate one when the helper
  does (its answer comes at the end). "Не ждать дальше" and its note appear on the local route only; stopping leaves the operation unsettled.
- Outcome (`pkgOutcome`): success goes to the leftover review. A refused removal shows "Windows не удалила приложение" with Windows' own error text, the
  code in hex, the `Get-AppPackageLog -ActivityID` line and the `PKG_DATA_RETURNED` note. An unknown outcome (stopped waiting, process died) shows
  "Исход удаления пока неизвестен" with "Проверить снова" (`package_reconcile`); the same strip is on the result screen. Purge is disabled with
  `PKG_UNSETTLED` on such an operation (the check mirrors `ops::is_unsettled`).
- Review: group `package` ("Данные приложения Store"). `plan.packagesUnread` shows a warn strip; the core already
  preselects nothing then.
- Result and History: a package operation reads the live state once when it opens (`reinstall_options`, `package_left`, no rights needed). While the
  family is not registered, a strip says only a new installation brings the app back and offers what exists: "Установить снова" when Windows still stores
  the package (dialog "Вернуть данные и установить" / "Только установить" / "Отмена", focus on the first; `package_reinstall`), "Открыть в Microsoft
  Store" for a Store-signed app (`open_store_page`, the URI is built in Rust), otherwise the text "Установите приложение тем же способом" and the App Installer
  URI as plain text with a copy button. The data row says `PKG_DATA_WAITS`, has no checkbox and is left out of "Восстановить всё" until the family is
  registered; then the pill "УСТАНОВЛЕНО СНОВА" and "Вернуть данные" (the per-item restore, swap) appear. A folder Windows left behind (`mutablePath`)
  is reported with "Показать в папке" and never touched (`package_left`). History rows of packages carry a STORE pill (`OpSummary.package`).
- Verified in the headless harness (dark, light, high contrast, 900x620, 1920x1080; contact sheets looked at) with mocks `pkgconfirm pkgconfirmcant
  pkgprogress pkgprogressh pkgfailed pkgunsettled pkgunsettledres pkgreview pkgrevunread pkgresult pkgwaits pkgsource pkgback pkgleft pkgreinstall
  pkghistory`; self-tests pkgguikeyssb and pkgresguikeyssb (19 checks: dialog focus and trap, Escape, safe defaults, keepData sent, reinstall dialog)
  plus focussb, keyssb, reskeyssb and pkgkeyssb pass. Private-use glyphs of the GUI files compared with the base commit: identical (one new escape,
  ``, the group icon).
- Not verified: a real removal in the GUI window (never on the real machine), the progress percent on a real deployment (only the stand-in and the lab
  helper route ran), the Store page of a real app, and the text of Windows' own error as the owner's Windows language shows it.

## Batch, force and who (S8)
- Batch (docs/batch.md): package rows are tickable (a framework or a part of Windows is not), the confirmation shows `Windows удалит пакет: <full name>`, a Store pill and one
  keep-data box for the queue; the helper route removes a package with `Request::RemovePackage`; a running app is skipped. `batch_run` takes `keepData`.
- Force (docs/force.md): `ForceRefusal::Package`, rule 3b. Who (docs/who-references.md): `WhoSource::Package`, listed last, read only for paths under WindowsApps or a data folder.
- GUI: "Это файлы приложения «…» из пакета: удалите его из списка программ" with "Открыть приложение"; the who card "Пакет приложения" (a fixed label: the hit
  carries the name). Harness shots `pkgbatch pkgbatchoff pkgbatchdone pkgforce pkgwho`, self-test pkgbatchkeyssb (7 checks); all self-tests pass.
- Tests: `batch_with_packages`, `force_refuses_package_paths`, `who_names_the_package` (`tests/msix_ops.rs`).

## Row 3a2 (provisioned packages)
Coded on branch `claude/provisioned`: see `docs/provisioned.md` (the provisioned list, the deprovision operation and its undo, schema 4, the helper requests, the GUI and the lab scenario `msix-provisioned`).

## Lab results (S6, 2026-12-05)
Scenario `msix-user` (docs/lab.md), runs 20261205-115210 (PASS, with `nsis-machine-svc` PASS as the regression) after 20261205-115002 and 20261205-115046 (scenario file and analyzer calibration).
- Sideloading works in Windows Sandbox: a guest-trusted self-signed certificate in `LocalMachine\TrustedPeople`, `Add-AppxPackage`; no Store, no Developer Mode.
- D5 gate (lab rule 26c): `RemovePackageWithOptionsAsync` succeeds with the data folder moved into the backup first; the package is gone afterwards and the folder is not recreated. Keep data stays the default.
- Lab rule 26g, shortcut 12: `Status` of the package was `Ok`, then `DeploymentInProgress, Servicing` for two samples (the removal took 0.43 s), then absent. That says `Servicing` is set while Windows removes, but one run with a 200 ms sampling does not cover the instant between the call and the flag, nor a removal that a crashed process left queued. Decision: the 15 minute floor stays (`package.rs`, docs/shortcuts-scan.md); upgrade only after a run that samples every 20 ms or a long removal.
- Rule 26 held: a running app is refused (`PKG_RUNNING:labstore.exe`), the crash after the keep exits 99 and `reconcile` through the helper rolls the data back (`PKG_DATA_RETURNED`), the removal kept one data item, `restore` skipped it and `restore-data` refused `PKG_DATA_WAITS` while the app was absent, the swap after `Add-AppxPackage` (`PKG_SWAPPED`, fresh folder in the backup) brought the note back, and a staged package registered again with its data; nothing under WindowsApps or another package's data folder was offered; the control twin was untouched.
- Deviations from the plan: the crash step uses a hook (`RunOptions.after_keep`) instead of a 1 ms poll of the backup folder (a race with the removal that follows); the note is checked by reading the file from the guest, not through `labstore.exe read`; the kept-data checks of rule 26 use the operation JSON of each helper session.
