# Safety, scoring and hidden programs

Hard blocks, the shared-with-other-app rules, the registry and path shapes they allow, the scoring weights and the hidden-program rules that decide what a scan may propose.

## Safety rules (source: `safety.rs`)
Protected roots (equal or ancestor blocked): drive roots, UserProfiles and every child profile, Profile, Public, Program Files (both),
ProgramData, AppData roots, UserProgramFiles, Start Menu folders, Startup, `canonical(temp)`, every zone root.
Protected trees (equal, ancestor or inside): Windows, Common Files (both), WindowsApps, `ProgramData\Microsoft`, `ProgramData\Package Cache`, `%LOCALAPPDATA%\Package Cache` (per-user Burn bundles),
`Roaming\Microsoft`, `Local\Microsoft`, `Local\Packages`, Documents, Pictures, Videos, Music, Downloads, Saved Games, Desktop, Public folders,
OneDrive, every other plain folder in UserProfiles (other users' profiles and Default; not ours, not Public), the data dir and the current exe's dir. Exception: a Shortcuts-group `.lnk` directly on a desktop or inside a Start Menu.
Checked against `env.folders` and the real system folders; if the real folders cannot be resolved every path is `Unverifiable`.
Store and MSIX packages (docs/store-apps.md): `WindowsApps` stays a protected tree (nothing inside a package's own folders is ever a candidate) and
`ModifiableWindowsApps` is a protected root. The one exception is `Group::Package`: `protected_reason` skips exactly the tree `Folders.packages_data`
(`%LOCALAPPDATA%\Packages`, only when its canonical form lies inside the profile) for a path whose parent is that folder and whose name is a valid
package family; every root and every other tree (other users' profiles included) is checked as usual. `scan::eval_path` then accepts it only when it is
the data folder of the target's own family (else `ProtectedPath`), and adds `AppStillInstalled` while that family is registered (an `Unverifiable` when
that cannot be read). So `Packages` itself, a file inside a family folder, another family's folder and a `Package` candidate of a registry program
are all blocked. Like every row without a block, the group is preselected (D1, below).

Registry: a key exactly one level below an Uninstall or App Paths root; a value directly inside a Run key (never the key);
a key one or two levels below a software root whose first component is not Microsoft, Classes, Policies, Wow6432Node, Clients, RegisteredApplications;
the `shell` key of a file type under a Classes root, HKCU or HKLM, in the 64-bit view (`safety::handler_base`): `<root>\<ProgID or protocol>\shell` or
`<root>\Applications\<name>\shell`. Extension keys (`.ext`), `SystemFileAssociations`, `Directory\Background`, the shared Windows bases (`*`, `Directory`,
`Folder`, `Drive`, `AllFilesystemObjects`, `DesktopBackground`, `Unknown`), `CLSID`, `Wow6432Node`, `HKU` and the 32-bit view are no shape and keep
their block. The shell has its own rules, see below and docs/handlers.md.
Two more shapes (docs/protocols.md): a protocol or ProgID key, `<root>\<one name>` (`safety::type_base`, same refusals as the shell base), and an
extension key `<root>\.<ext>` or its default value (`safety::ext_base`, never a system extension). `references::type_problem` and `ext_problem` judge them
in `scan::evaluate` and again at apply; a named value in one of the usage places (`usage::place_of`, docs/usage-traces.md) is a shape too and is judged by
`usage::problem`. A well-known scheme (`SYSTEM_SCHEMES`, `ms-*`) is never offered whole.
One exception under Microsoft (`safety::MS_PRODUCTS`, scan section F2): the key `Software\Microsoft\<name>` of a product on the allow list is a shape too, see
"Microsoft products" below. Every other key under `Software\Microsoft` stays `ProtectedRegistry "reserved vendor key"`.
A revert (`RegRevert`, writes a recorded value back) is allowed only for: a named value directly in a Run key; the default value of a key exactly one
level below an App Paths root; any value in a key at any depth below a software root whose first component is not reserved. Everything else (Uninstall
entries, Classes, Services, Microsoft, Policies, outside every root) is `ProtectedRegistry`; an unknown value type is `Unverifiable`.

Hard blocks (never overridable, recomputed at apply): ProtectedPath, OutsideAllowedZone, NonCanonicalPath (parent is not canonical:
8.3 names, trailing dot or space, junctions, SUBST), SharedWithOtherApp, AppStillInstalled, ProtectedRegistry, TooLarge (over 200000 files or
5000 registry nodes), Unverifiable (any failure while computing identity: fail closed), OtherVolume (the path lies on another drive that is not a local NTFS volume; another local NTFS drive is deleted without a copy, see "Deletion without a copy" below),
Unsupported (a driver, a per-user service, an unknown service type, a task with an action other than a program, a file-type menu entry that runs through
a COM handler or a submenu, a command with extra values such as a Windows Installer descriptor, a machine-wide command (HKLM shell, Run value or App Paths
default) that names a variable whose value depends on the user: report only).
Machine-wide shells add two blocks (docs/handlers.md, rule 5): a key of the shell tree owned by TrustedInstaller is `ProtectedRegistry`, a command whose file
lies in a Windows component folder is `ProtectedPath`.
Windows services and scheduled tasks have their own rules (a program that belongs to Windows, `\Microsoft` tasks, dependents, places of other programs):
see docs/services.md.
Launcher games (docs/launchers.md): Steam's per-game places (shader cache, Workshop files, downloading, temp, the signed-in account's `userdata\<id>`) and the game's own `steam\games\<40 hex>.ico` are exact paths that lose only `OutsideAllowedZone`, at scan, apply and restore; every other block stays. The own Uninstall key is `AppStillInstalled` while Steam lists the game. The Steam root, a library root and a `steamapps` folder are never a program folder. Another account's `userdata` and the saves in Documents are report only.

SharedWithOtherApp (`safety::Anchors`, applied in `scan::evaluate`, so a scan and an apply use the same rule):
- Who counts as another app: every `list_apps(env, true)` entry except the target's own (`ops::others`), read live at scan and again at apply:
  visible programs and hidden (`SystemComponent`) ones; nameless entries, updates and `ParentKeyName` children are not seen.
- Packages (D4): every listed Store or MSIX package is another app, hidden ones included, except frameworks and a sparse package whose external
  folder equals or lies inside the target's own install or derived folder (`ops::others`; a program's Windows 11 menu identity must not block that
  program's own settings). A package anchors like a program through its display name and publisher (settings folders and Software keys by name) and
  through its installed folder (a registry text that points into it is another app's). A package read that fails does not stop the scan: the plan says
  so (`Plan.packages_unread`) and `ops::note_unread` preselects nothing.
- Their anchors: install folder, uninstaller exe and icon, plus their existing settings folders (`<AppData>\[<publisher>\]<name>`) and
  Software keys, named by the same rule as the target's own settings candidates (`scan::name_pairs`, every name variant including the
  version-free one). An app without InstallLocation also gets a derived folder (its uninstaller's folder when the icon sits beside it,
  outside the Windows folder, as `find_anchor` does for the target); that folder is used only by the reference rule below.
- A path is blocked when it equals or contains an anchor or settings folder, or lies inside another app's install folder that does not
  contain ours; an install-folder child holding an uninstaller other than ours is blocked; a shortcut whose target meets the path
  rule is blocked, and a shortcut whose target cannot be read is `Unverifiable`.
- A registry key is blocked when it equals or contains another app's settings key (same hive and view). Another app's Uninstall entry (its
  `sources`, hidden programs included) is such a key too, so a trace can never propose it.
- A registry value (a Run value or a revert) is blocked when its key equals or lies inside another app's settings key or Uninstall entry
  (`Anchors::key_inside`).
- A registry key or Run value is blocked when any REG_SZ, REG_EXPAND_SZ or REG_MULTI_SZ text in it (the whole captured tree for a key)
  equals or points into another app's install or derived folder. The text is expanded twice, in the process environment and in the system one
  (`expand.rs`; `scan::value_refers`), and either match blocks: blocks only add, so a variable that differs cannot hide a reference. An app whose folder contains ours (a host and its plugin) claims
  nothing, a drive root or protected root is never counted as an app's folder here, and the target's own Uninstall entry is exempt
  (a launcher's uninstaller may live in another app's folder).
- A handler shell (`references::shell_problem`, docs/handlers.md) is blocked when any verb runs a file outside the program's folder or no file, when the
  same file type has other commands in another Classes root (`SharedWithOtherApp`), or when a verb's file still exists (`AppStillInstalled`), and, like
  every registry key, when any text value of the tree points into another app's install or derived folder.
- For an operation with a Windows Installer manifest (scan and apply, not previews): a path at or above a component registration of another
  product, of another user's installation or of any permanent component, or a SharedDLLs entry, or a file in the folder of such a component, is
  SharedWithOtherApp; one at or above a registration Windows Installer still keeps for the program itself is AppStillInstalled (docs/msi.md).

## Startup entries (`startup.rs`, docs/startup.md)
A startup entry is switched only when it is not `report_only` (RunOnce, policy Run, links, packages, unknown approved flags) and has no block: `ProtectedPath` for a Windows place (`system`), a security product (Security Center),
an unverifiable state. Deleting adds the Windows place block and the `revived` check (the file must still be confirmed gone at apply) and refuses stored-password tasks and own-account services. Candidates of the
broken-entry delete are Weak (`TargetMissing` +15); the apply is the manager's own dialog (`selected: false`). The registry rule accepts named values of the non-policy Run keys (`env.startup.keys`) as RegValue targets.

## Browser extensions (`browser.rs`, docs/browser-extensions.md)
- Shapes: `browser::shape_of` recognises an extension key (`...\Extensions\<id>`), a Firefox sideload value, a native messaging host key and a numbered force-install value, each only at its exact depth and only in a place of the table. `registry_blocks` lets such a target through (no hard block) and `browser::problem` judges it: untied, claimed by another program, Windows' own, and the five policy rules (managed machine, local Group Policy, a gap in the numbered list, another hive's list, bad data).
- Groups `Browser` and `Policies` are preselected like every unblocked row (D1); the window and the CLI ask before they act. Host keys are `Group::Registry`.
- A reading rule for everything here: the registry is read, a browser profile is read only by the manager and only in a non-elevated process; no browser is started by the scan.

## Package managers (`manager/`, docs/package-managers.md)
Every Scoop and Chocolatey root found is a protected root in every process (Scoop: root, `apps`, `persist`, `shims`, `buckets`, `cache`, `modules`; Chocolatey: root, `lib`, `lib-bad`, `lib-bkp`, `.chocolatey`, `bin`, `tools`, `logs`, `extensions`, `helpers`, `config`, `redirects`, `cache`). Only exact places lose `OutsideAllowedZone`: Scoop `persist\<name>` and `cache\<name>#*` files (Data, never preselected), and after an own-uninstaller run of a Chocolatey row its `lib\<id>`, `.chocolatey\<id>.*` and the meta's two, as one choice (`Candidate.together`, a partial choice is refused with `MANAGER_RECORD_SPLIT`). The lift also needs `place_trusted` (unelevated and not protected, or the root inside the own profile, or admin-only). A manager row has no publisher, so a name alone never preselects another folder. No kill, no `--purge`, `--force` or `-x`.

## Microsoft products

`Software\Microsoft` is reserved, so a removed Microsoft program leaves its key behind. A short allow list (`safety::MS_PRODUCTS`: key name, owner names,
blocking package families) lets the scan offer the key of one product when its own program was removed. Measured on the owner's machine, 2026-12-07:
OneDrive and PowerToys keep one key each (`Software\Microsoft\OneDrive`, `Software\Microsoft\PowerToys`); the new Teams is a Store package that
may share `Software\Microsoft\Teams`.

| Key | Owner names (Uninstall display name) | Blocked while this package family is registered |
| --- | --- | --- |
| `OneDrive` | Microsoft OneDrive | none |
| `PowerToys` | PowerToys, PowerToys (Preview) | none |
| `Teams` | Microsoft Teams classic, Microsoft Teams, Teams Machine-Wide Installer | `MSTeams_8wekyb3d8bbwe`, `MicrosoftTeams_8wekyb3d8bbwe` |

The key is offered (group Data, F2 in `scan.rs`) only when all hold: the program is a Win32 entry (not a package, not a forced
removal); its publisher is Microsoft (`scan::is_microsoft`, "Microsoft", "Microsoft Corporation", "Microsoft Corp."); one of its name variants equals an
owner name of the entry (`ms_entry_of`); no other installed program matches an owner name of the same entry (`anchors_of` adds the key to the anchors, so
the key is `SharedWithOtherApp`); no blocking package is registered for the user (`msix::registered`; a failed read is `Unverifiable`); and, for HKLM,
the program has an HKLM Uninstall entry (else `OutsideAllowedZone`) and the key is not owned by TrustedInstaller. `safety::ms_key_rule` is the pure rule,
`scan::ms_key_problem` supplies the facts in `evaluate`, so a scan and an apply judge the same. A made-up id for any other Microsoft key is
`ProtectedRegistry`. Adding a product: one line in `MS_PRODUCTS` (lowercase-unique key, test `ms_products_lowercase_unique`), a measurement of what its
removal leaves and of what shares the key, and a row in the table above. Tests: `crates/core/tests/microsoft.rs`, `ms_key_rule_table`.

## Provisioned packages (`safety.rs`, docs/provisioned.md)
- Read-side block, no rights: publisher id `cw5n1h2txyewy` (Microsoft Windows: Widgets, Cross Device) is `PKG_SYSTEM`.
- `PROVISION_KEEP` (blocks with `PROV_ESSENTIAL`, publisher id `8wekyb3d8bbwe` required): `Microsoft.WindowsStore`, `Microsoft.StorePurchaseApp`, `Microsoft.DesktopAppInstaller`, `Microsoft.SecHealthUI`, `Microsoft.MicrosoftEdge.Stable`, and the runtime prefixes `MicrosoftCorporationII.WinAppRuntime.`, `Microsoft.WindowsAppRuntime.`, `Microsoft.VCLibs.`, `Microsoft.UI.Xaml.`, `Microsoft.NET.Native.`, `Microsoft.DirectXRuntime`, `Microsoft.Services.Store.Engagement`. On the owner's machine 8 of 45 entries are blocked and 37 can be deprovisioned.
- `PROVISION_WARN` (a dialog line, no block): `Microsoft.ScreenSketch` (`PROV_WARN_SNIP`), `Microsoft.WindowsTerminal`, `Microsoft.WindowsNotepad`, `Microsoft.Windows.Photos` (`PROV_WARN_DEFAULT_APP`), `Microsoft.XboxIdentityProvider`, `Microsoft.Xbox.TCUI` (`PROV_WARN_XBOX`), `Microsoft.HEVCVideoExtension` (`PROV_WARN_PAID`); a package laid down by a Win32 installer (not Store-signed) gets `PROV_WARN_WIN32`.
- The helper recomputes every block; nobody or unknown holders need the user's explicit `lossOk`.

## Scoring (calibrations, not measured)
InInstallDir +45, InstallDirCorroborated +35 (reference candidates only, never install-dir children), RefersToInstallDir +30,
TargetMissing +15, OwnUninstallEntry +60, ExactAnchor +60, ExactName +20, PublisherMatch +10, UserDataLikely -50, OutsideKnownZones -20.
Trace evidence (a trusted journal only, see docs/tracing.md): TraceCreated +100 (`W_TRACE_CREATED`) when the candidate is the confirmed install folder,
holds it or lies inside it, or also has positive heuristic evidence; +50 (`W_TRACE_FAR`) otherwise; TraceModified +50 (`W_TRACE_MODIFIED`) on reverts.
MsiComponent (docs/msi.md) only tops up: to 50 (`W_MSI`) for a registered file or a component folder named like the program, to 35 (`W_MSI_FOLDER`) for any other component folder, never above the other evidence; it never makes a candidate Safe. `InnoLog` (docs/inno.md) uses the same two caps for the logged paths of an Inno Setup uninstaller (section N), and the two manifest codes share one budget (`top_up_manifest`), so together they never reach Safe either; a log that another account can write steers the scan only through a name-bound folder in the user's own AppData roots.
A package's own leftovers (docs/store-apps.md): its AUMID shortcuts (`shell:AppsFolder\<family>!<app>`, RefersToInstallDir +30, ExactName +20, TargetMissing +15
once the family is gone) and, when Windows left it, its data folder (ExactAnchor +60, TargetMissing +15 = 75): Review.
Tiers: any block Blocked; >=80 Safe; 40-79 Review; below 40 Weak. **Every row without a block is preselected** (`default_selected`, the owner's decision D1,
2026-12): the review is the user's check and the blocks are the only refusals. Group, tier, `UserDataLikely` and a forced removal (Q1) no longer keep a row
unticked. The one exception (the owner, 2026-12-13, after the lab's `trace-machine` caught a background writer's folder): a far trace row, created by the traced
install away from the program's folder with no other positive evidence (`W_TRACE_FAR`), is offered but not ticked, because another program's writer looks the same. What the apply still asks before it acts is a confirmation, not a missing tick: services and tasks, reverts and rows deleted without a copy
(`uni apply` skips them from the default choice unless `--confirm-system`, `--confirm-reverts` or `--confirm-no-copy` is given, docs/cli.md; the window asks in
dialogs). Two cases clear every tick: `ops::note_unread` (the Store packages or Chocolatey could not be read, so the sharing check is incomplete) and a member of a
Chocolatey record with a blocked member (`scan::scan`, the record is one choice). The managers' own dialogs (startup, browser) keep `selected: false`. Expected values are asserted in
`tests/scan.rs` and `tests/trace.rs`. The weights are calibrations, not measurements.

## Hidden programs (`inventory.rs`, `ops.rs`)
- What is listed. `list_apps(env, include_hidden)` returns the programs Apps & Features lists; with `include_hidden` it adds entries with `SystemComponent=1`
  (`HiddenReason::SystemComponent`, the only variant). Nameless entries, updates (`ReleaseType` update, hotfix, security update) and `ParentKeyName` children stay
  invisible and are not other apps. Measured on the owner's machine (read-only, 2026-11-18): 344 Uninstall keys, 94 visible programs, 188 `SystemComponent`
  entries (Visual C++ and .NET runtimes, SDK parts, Visual Studio MSIs, ASUS and RGB HALs, 19 NVIDIA components, Python and PowerToys MSIs, the WebView2
  Runtime), 62 nameless keys, no named entry with `ParentKeyName` or an update `ReleaseType`, no hidden twin of a visible program and no hidden folder equal to,
  holding or inside a visible app's folder.
- Twin rule. Visible entries are deduplicated first; a hidden entry equal to a listed program (name, version, uninstall command, folder) is dropped, so
  `list_apps(env, true)` is the default list plus hidden extras and ids and sources of visible programs never change.
- Callers. `true`: `find_app` (so `describe`, `preview`, `begin` see hidden targets), `ops::others` (scan and apply) and the verify step of `apply`.
  `false`: the GUI list unless the toggle is on, `uni list` unless `--hidden`, and `trace::link` (a hidden component installed alongside never links).
- Guard. `ops::begin(env, id, hidden_ok)` refuses a hidden entry unless `hidden_ok`; the GUI sends it only after the user ticks the confirmation. One
  confirmation for every hidden entry; no publisher rule (publisher text can be spoofed and is localized) and no bundle rule.
- GUI. The programs screen has a per-session "Показать скрытые" toggle; hidden rows carry a warning pill, the card a warning strip, and the uninstall
  dialog a checkbox that keeps "Запустить деинсталлятор" disabled until ticked.
- Looks like a shared component (roadmap 14, U3). `InstalledApp.shared_component` is set by `inventory.rs` from `installed_with::looks_shared` (name words such as
  runtime, redistributable, sdk, driver, java, directx, as `installed_with::why_not` uses them, plus framework, prerequisites, codec, Npcap and the .NET host and pack names, for the warning only), for visible and hidden registry programs alike. It is a hedged
  warning only, never a block and never a new checkbox: the single confirmation and the batch confirmation (a pill per row, one strip) say "похоже на общий
  компонент" and name no kind, because the rule also matches SDK rows and standalone words. When the dependents strip (`dependsOn`) already shows, the component
  strip is not added to the single confirmation. `uni prepare` marks the entry line. Packages, manager rows and forced targets keep `false`. Misses and false
  positives are in docs/shortcuts.md "Hidden confirmation".
- Bundles. A hidden MSI of a WiX Burn bundle leaves the bundle installed and visible, so the bundle's anchors block shared leftovers; the MSI's own folder
  children are offered at Review and never preselected. A hidden target that is itself a `ParentKeyName` parent: its children are not other apps and only
  `app.sources` are offered.
- Effect of counting hidden programs as other apps (real data, preview dump of the 94 visible programs before and after, 2228 lines): one candidate changed,
  the PowerToys (Preview) x64 settings folder `...\AppData\Local\PowerToys` went from Weak to Blocked (`SharedWithOtherApp`, it contains the install folder of the
  hidden PowerToys MSI); nothing else, no install-folder status changed. Preview of the 188 hidden programs: 929 candidates, 15 preselected (all Safe), no errors.
- Lab proof: `shared-suite-hidden` (the nested plugin hidden) was FAIL before the change (run 20261118-235415, 7 unblocked offers removed) and PASS after
  (run 20261119-000039).

Look-alike folders as candidates (docs/lookalike-names.md "Removal", switched off): the group `lookalike` is always Weak (`W_LOOKALIKE = 15`, below `REVIEW_AT`, a `const` assert), preselected like every unblocked row (D1), `--confirm-lookalike` is accepted and ignored; a folder another listed program names (equal name, tool-prefix parent, sibling token, a child named like it), another program's install or settings folder, the install folder's family, and Epic's install records block it; every read fails closed.

## Deletion without a copy (D2, roadmap simplify-review)
The quarantine lives in the store's data folder, so a copy cannot be made across volumes. A path on **another local NTFS volume** (file system name `NTFS`, drive
type fixed or removable, `paths::local_ntfs`) is therefore deleted for good, with no backup, after one confirmation:
- Scan (`scan::eval_path`): such a path gets no `OtherVolume` block. `Candidate.no_copy` is set in `scan::make` when the identity's volume differs from the data folder's
  and no `OtherVolume` or `Unverifiable` block stands. Any other other-volume path (a network drive, exFAT, ReFS, a UNC path, an unreadable volume) keeps
  `OtherVolume` with the detail `NOT_LOCAL_NTFS`. An unreadable data volume keeps `Unverifiable` and is refused at apply (`DATA_VOLUME_UNKNOWN`).
- Apply (`ops::no_copy_branch`, a pure function of the live volume, the data volume, the plan row's `no_copy` and `local_ntfs`): quarantine when the volumes are equal;
  no copy only when they differ, the object is local NTFS and the plan row said `no_copy`; otherwise `Changed` with `NO_COPY_UNSEEN` (the volume changed since the
  scan: look again) or `Blocked` (`NOT_LOCAL_NTFS`, `DATA_VOLUME_UNKNOWN`).
- The delete (`paths::delete_checked`): the object is opened as itself and its identity compared with the plan's; another object is left alone (`Changed`). A file or a
  link is deleted through that handle (a link as the link, never its target; read-only included). A folder is held without delete sharing, renamed through the handle to
  its tomb `~uni<item index>` in the same parent, emptied child by child (`remove_dir_all` does not follow links) and deleted through the same handle: a folder with
  an open file inside fails the rename (error 5) with nothing deleted (`Locked`/`AccessDenied`), and nothing is ever deleted by path after the check.
- The record (`ItemRecord.no_copy = { id, tomb }`) is saved before the delete starts, with no quarantine path. Success: `Removed` with the detail `DELETED_NO_COPY`.
  A delete that fails part-way renames the folder back under its own name: `Failed` with `PARTLY_DELETED` (scan again; never retried). If the rename back fails too, the
  item stays `InProgress` and the next apply of the operation (retry, "Повторить", `uni apply --retry`) finishes it (`ops::finish_tombs`: only a stored name of the
  shape `~uni<1 to 6 digits>`, only in the parent of the item's own path, only a plain folder whose identity equals the record's; anything else is `Changed`). A scan, a
  purge and the package flow only look at a tomb (`recover_in_progress` closes a record only when the original and the tomb are both certainly absent).
- Restore: these items have no backup. `uni history` and `uni restore` say "N item(s) were deleted without a backup and cannot be restored"; an operation of only such
  items offers no restore (`uni restore` exits 2); when everything else was restored the operation ends `PartiallyRestored` with `NO_COPY_LEFT`. `retention_from` never
  ages out an operation that holds no backup.
- A protected operation's quarantine volume is the ProgramData volume, so leftovers in a profile on another NTFS drive become no-copy rows for it; a portable copy of the
  program (docs/portable.md) on another drive does the same for every file leftover on C:.
- Shortcuts (`// shortcut:` in `paths.rs`, `scan.rs`): an interrupted folder delete is finished only by the next apply of that operation; a delete that fails part-way
  leaves the folder partly deleted; no-copy needs a local NTFS volume (upgrade: measure ReFS, exFAT, SMB); there is no per-volume quarantine (upgrade: one quarantine folder
  per volume if users want undo across drives).

## Lifting a block by hand (roadmap simplify-review S3)
A row the scan blocked is applied only when the user lifts it, and only with the plan they saw. `ops::apply_lifting(env, op_id, plan_ms, ids, unblock)` (the window's `apply`
command and the helper's `Apply.unblock` carry the list; `ops::apply` and `apply_seen` never do) is `apply_seen` plus the ids the user ticked past their block.
- **Binding.** An id in `unblock` that is not in `ids` is ignored. More than 1000 ids, or an id over 2048 characters, is refused whole (`UNBLOCK_TOO_MANY`). A startup, browser,
  package or provision operation refuses a non-empty list (`UNBLOCK_KIND`). A plan-blocked row (any block, or tier `Blocked`) that is not lifted is `Blocked` with the plan's own
  first block, whatever the live check says (a clean live check never frees a blocked row). A retry of the same plan (the window's retry, `uni apply --retry`,
  `close_and_retry`) lifts again from `ItemRecord.unblocked_ms == plan.created_ms`; a rescan makes a newer plan and the lift lapses. `unblocked_ms` is written only when a lift
  was accepted (after every check below, before the journal).
- **What a lift is.** The generic removal of the target's type, with the same backup: a path goes to the quarantine (or is deleted without a copy), a key, value, service,
  task or rule is captured first. Nothing about the removal itself is relaxed: identity compare, the handle checks, `force::check`, `forced_in_scope`, the startup `revived` check
  and the vanished-value rule all stay.
- **The live check.** The live blocks (after `browser::untie`) must be a subset, as a set of code, detail and path, of the plan row's blocks: a block the user never saw is
  `Blocked` with `LIFT_UNSEEN` ("scan again"). If the plan row had an identity the live one must equal it (`Changed` otherwise). If the plan row had none (`Unsupported` and
  `Unverifiable` rows are liftable) the identity is read at apply and used for the item and its backup; if it still cannot be read the item is `Failed` with
  `CANNOT_READ_NOW` and nothing is deleted.
- **Never lifted** (`Blocked`, no `unblocked_ms`; the window and the CLI refuse them up front through `safety::can_lift`): a plan or live `NonCanonicalPath` (the path does not name
  the object it seems to); any `OtherVolume` block (a network drive or non-NTFS volume has none of the identity and lock facts the delete relies on); Uniinstaller's own files
  (`ops::own_tree`: the data folder, the protected store and its folder, the folder of the running program; a path inside one of them or above one of them, `OWN_FILES`); a
  changed object; a link or junction in the path (the handle checks); `DATA_VOLUME_UNKNOWN`; a split Chocolatey record (below); and in a sandbox anything outside its own root and
  registry base (`Env.sandbox_scope`, `OUTSIDE_SANDBOX`; the key is compared by hive and path prefix at a backslash, so `<tag>x` is outside `<tag>`).
- **Records.** A Chocolatey `together` record is one choice: when a chosen member's record has plan-blocked members, every blocked member must be lifted (explicitly or from the
  record), else `MANAGER_RECORD_SPLIT`; the "all members chosen" rule stays.
- **Restore.** A lifted item comes back past `ProtectedPath`, `OutsideAllowedZone` and the registry-shape blocks (the user removed it past exactly these); `NonCanonicalPath`,
  `Unverifiable`, the quarantine-path check and the services' and tasks' own checks stay, and an object that cannot come back exactly (a firewall rule outside the folder, a
  driver service) answers `Failed` or `Conflict`, never `Restored`.
- **Rights.** The scan probes `needs_rights` for blocked path rows too (not `NonCanonicalPath` or `OtherVolume`), so a lifted row that needs the store's rights is routed to it.
- **Look-alike rows.** A blocked look-alike row is walked (docs/lookalike-names.md), so it has an identity and can be lifted.
- Tests: `crates/core/tests/unblock.rs` (15), `tests/helper.rs` `an_apply_lifts_through_the_pipe_and_the_list_is_capped`, the `helper.rs` request round-trip.
- Threat model: docs/elevation.md, "Lifting a block".

