# Safety and scoring

Hard blocks, the shared-with-other-app rules, the registry and path shapes they allow, the scoring weights that decide what a scan may propose. The hidden-program rules are in `docs/hidden-programs.md` and the deletion without a copy is in `docs/no-copy.md`.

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
5000 registry nodes), Unverifiable (any failure while computing identity), OtherVolume (unavailable or unsafe
[secondary quarantine](volume-quarantine.md), a reserved vault name or an unsupported drive),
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
- Registry writes stay in their own hive (`registry.rs`, `stay_in_hive`). `registry::open` follows registry links, so a link inside the user's hive could lead an elevated
  helper into another loaded user's hive, past the read-only `guard_users`. Every `open` with write access, every `create` (below the deepest existing ancestor, which is
  checked first, so a link leaves no empty keys behind it) and every key `restore_node` creates is checked on the handle that is then written: its own name (`NtQueryKey`)
  must be the user's root or its `_Classes` root and below (HKCU), or below `\registry\machine` (HKLM). The test is containment, not equality with the expected name:
  `HKCU\Software\Classes` is `<root>_Classes`, `CurrentControlSet` is `ControlSet001`, and view 32 is redirected for some keys and not for others. A failed name read
  refuses (fail closed). `delete_key` also refuses a key that is, or holds, a link: `RegDeleteTreeW` follows links (measured), so deleting a link would delete its target's
  whole tree.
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
- `browser::shape_of` recognizes an external extension key, a Firefox sideload value, a native host key and a numbered
  installation policy at the exact registered depth. `browser::problem` checks program ties, sharing, Windows ownership
  and management. `Browser` follows the ordinary unblocked selection rule. Hosts belong to `Registry`.
- `BrowserPolicy` is permanent. It covers the browser branches of the known policy roots, including unparsed sibling
  settings, values, reverts, subkeys, enclosing key deletions and either registry view. A policy is never selected.
  Protected registrations are checked again at apply. Profile contents and archive metadata provide no deletion evidence.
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
install away from the program's folder with no other positive evidence (`W_TRACE_FAR`), is offered but not ticked, because another program's writer looks the same. What the apply still asks before it acts is a confirmation, not a missing tick: services and tasks, reverts and legacy rows deleted without a copy
(`uni apply` skips them from the default choice unless `--confirm-system`, `--confirm-reverts` or `--confirm-no-copy` is given, docs/cli.md; the window asks in
dialogs). Two cases clear every tick: `ops::note_unread` (the Store packages or Chocolatey could not be read, so the sharing check is incomplete) and a member of a
Chocolatey record with a blocked member (`scan::scan`, the record is one choice). The managers' own dialogs (startup, browser) keep `selected: false`. Expected values are asserted in
`tests/scan.rs` and `tests/trace.rs`. The weights are calibrations, not measurements.

### Seeded registry review

The sandbox adds a closed set of registry records through `mentions/review.rs` (see `docs/mentions.md`).
D1 leaves a vendor value unticked when the first-level name, publisher, location and value name do not establish a tie.
A confirmed folder gives no ownership points for that value. Mark it for individual selection even on older plans
that scored it Safe. The group checkbox can clear a manual selection and cannot add one.
The ordinary shape checks still apply to all other targets. The review requires a valid sandbox scope, checks the exact
unit at apply and checks the scope again for restoration. The real system retains its report-only behavior.

## Lifting a block by hand (roadmap simplify-review S3)
A row the scan blocked is applied only when the user lifts it, and only with the plan they saw. `ops::apply_lifting(env, op_id, plan_ms, ids, unblock)` (the window's `apply`
command and the helper's `Apply.unblock` carry the list; `ops::apply` and `apply_seen` never do) is `apply_seen` plus the ids the user ticked past their block.
- **Binding.** An id in `unblock` that is not in `ids` is ignored. More than 1000 ids, or an id over 2048 characters, is refused whole (`UNBLOCK_TOO_MANY`). A startup, browser,
  package or provision operation refuses a non-empty list (`UNBLOCK_KIND`). A plan-blocked row (any block, or tier `Blocked`) that is not lifted is `Blocked` with the plan's own
  first block, whatever the live check says (a clean live check never frees a blocked row). A retry of the same plan (the window's retry, `uni apply --retry`,
  `close_and_retry`) lifts again from `ItemRecord.unblocked_ms == plan.created_ms`; a rescan makes a newer plan and the lift lapses. `unblocked_ms` is written only when a lift
  was accepted (after every check below, before the journal).
- **What a lift is.** The generic removal of the target's type, with the same backup: a path goes to the quarantine (or follows a legacy D2 decision), a key, value, service,
  task or rule is captured first. Nothing about the removal itself is relaxed: identity compare, the handle checks, `force::check`, `forced_in_scope`, the startup `revived` check
  and the vanished-value rule all stay.
- **The live check.** The live blocks (after `browser::untie`) must be a subset, as a set of code, detail and path, of the plan row's blocks: a block the user never saw is
  `Blocked` with `LIFT_UNSEEN` ("scan again"). If the plan row had an identity the live one must equal it (`Changed` otherwise). If the plan row had none (`Unsupported` and
  `Unverifiable` rows are liftable) the identity is read at apply and used for the item and its backup; if it still cannot be read the item is `Failed` with
  `CANNOT_READ_NOW` and nothing is deleted.
- **Never lifted** (`Blocked`, no `unblocked_ms`; the window and the CLI refuse them up front through `safety::can_lift`): a plan or live `BrowserPolicy` or `NonCanonicalPath` (the path does not name
  the object it seems to); any `OtherVolume` block (including a reserved quarantine name or an unverified drive or store); Uniinstaller's own files
  (`ops::own_tree`: the data folder, the protected store and its folder, the folder of the running program; a path inside one of them or above one of them, `OWN_FILES`); a
  changed object; a link or junction in the path (the handle checks); `DATA_VOLUME_UNKNOWN`; a split Chocolatey record (below); and in a sandbox anything outside its own root and
  registry base (`Env.sandbox_scope`, `OUTSIDE_SANDBOX`; the key is compared by hive and path prefix at a backslash, so `<tag>x` is outside `<tag>`).
- **Records.** A Chocolatey `together` record is one choice: when a chosen member's record has plan-blocked members, every blocked member must be lifted (explicitly or from the
  record), else `MANAGER_RECORD_SPLIT`; the "all members chosen" rule stays.
- **Restore.** A prior approval cannot restore a browser policy, even from a legacy backup. The backup remains available.
  A lifted item comes back past `ProtectedPath`, `OutsideAllowedZone` and the ordinary registry-shape blocks. `NonCanonicalPath`,
  `Unverifiable`, the quarantine-path check and the services' and tasks' own checks stay, and an object that cannot come back exactly (a firewall rule outside the folder, a
  driver service) answers `Failed` or `Conflict`, never `Restored`.
- **Rights.** The scan probes `needs_rights` for blocked path rows too (not `NonCanonicalPath` or `OtherVolume`), so a lifted row that needs the store's rights is routed to it.
- **Look-alike rows.** A blocked look-alike row is walked (docs/lookalike-names.md), so it has an identity and can be lifted.
- Tests: `crates/core/tests/unblock.rs` (15), `tests/helper.rs` `an_apply_lifts_through_the_pipe_and_the_list_is_capped`, the `helper.rs` request round-trip.
- Threat model: docs/elevation.md, "Threat model"; the request: docs/helper.md, "Lifting a block".
