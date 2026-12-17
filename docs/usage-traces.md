# Usage traces (roadmap rows 13 and 13a)

## What it is
After an uninstall Windows still remembers that the program's files were started: the MuiCache names, the Compatibility Assistant store, AppCompat Layers
flags and the UserAssist counters. The scan offers those values in its own group "Следы использования", **values only, preselected like every unblocked row (D1)**. A value is
offered only when its own encoding decodes to the exact path of a file inside the confirmed folder of the program that is gone now.
Code: `crates/core/src/usage.rs` (`place_of`, `path_of`, `find`, `problem`, `rot13`), section K4 of `scan.rs`, `safety::registry_blocks` (the shape),
`Group::Traces`. Tests: `crates/core/tests/usage.rs`, unit tests in `usage.rs`.

## Additional sandbox traces

After K4 the seeded sandbox can add six more trace shapes through [registry review](mentions.md#sandbox-review-s3).
They cover GPU preferences, Jump List data, error reporting, NonPackaged consent, tray icon settings and UFH shortcuts.
They use the checks in `mentions/places.rs`. A matching path in an unrelated record is insufficient. Real systems
keep the existing targeted rules and the separate read-only report.

## Places read (`env.rs`: `app_compat`, `mui_cache`, `user_assist`)
| place | key | value name | decoded |
|---|---|---|---|
| MuiCache | HKCU `Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache` | `<path>.FriendlyAppName` / `.ApplicationCompany` | the path |
| Compatibility Assistant | HKCU `...\AppCompatFlags\Compatibility Assistant\Store` | the path | the path |
| Layers | HKCU, HKLM 64 and 32 `...\AppCompatFlags\Layers` | the path | the path |
| UserAssist | HKCU `...\Explorer\UserAssist\{GUID}\Count` | ROT13 of the path | the path, or `{known-folder GUID}\rest` through `Folders::named` |
Known folders (`KNOWN_FOLDERS`): ProgramFiles (and its X64 id), ProgramFilesX86, Programs, CommonPrograms, Desktop, PublicDesktop, LocalAppData, RoamingAppData.

## Rules (`usage::problem`, scan and apply)
The key is one of the places; a confirmed folder exists; the name decodes to a path (else `Unsupported`); the path is inside the folder and is not the
folder (else `OutsideAllowedZone`); it does not point into another program's folder (`SharedWithOtherApp`, a nested program stays its own); the file is gone
(`symlink_metadata` NotFound; present = `AppStillInstalled` with `Block.path` set to that file, other errors `Unverifiable`). After an apply that removes the file,
the result screen offers the rescan first (`Verify.rescan_may_find`, docs/handlers.md "Rescan hint"). `find` keeps at most 5,000 values read per place and 300 kept.
Apply is the ordinary registry value delete with a backup (`Ident::Value`); restore writes the value back only into an existing key and only when absent
(a missing place is a `Conflict`). HKLM Layers values need administrator rights like every HKLM value.

## Shortcut paths at begin (`Operation.links`)
UserAssist often names a shortcut, not the exe (`{Programs known folder}\Vendor\App.lnk`), and the Programs folder is not the program's folder. So `ops::begin`
records the Start Menu and desktop shortcuts that point into the program's own folder (`scan::own_folder_raw`: the `InstallLocation`, else the uninstaller's
folder when the icon sits beside it; `usage::capture_links`, the same folder depths and target test as scan section C; the folder must pass `dir_problem`, as for `ext_ids`; at most 50, sorted, no duplicates; a failed read records none and never fails `begin`; package and forced operations record none)
into `Operation.links`. A UserAssist value whose decoded path equals one of them (`norm`, case-insensitive) and whose shortcut is gone now is a trace, with
the same rules as above (`usage::find` in the scan, `usage::problem` again at apply through `Anchors.links`, which carries the list; a preview has none).
A shortcut that is back blocks `AppStillInstalled`. MuiCache, the Compatibility Assistant store and Layers are not matched this way (they hold exe paths).
The field is additive (`serde(default, skip_serializing_if)`), see docs/data-model.md. Tests: `crates/core/tests/usage.rs` (`links_are_recorded_at_begin`,
`userassist_by_recorded_link_is_offered`, `link_still_present_blocks`, `manifest_without_links_is_byte_identical`).

## Measured (2026-12-07, owner's machine, read only)
MuiCache 762 values (Termius 2, Antigravity 2, Delegator 1); Compatibility Assistant 211 (Termius 1, Antigravity 1, Music Transfer 1); Layers HKCU 0,
HKLM 1; UserAssist: Delegator 1 and Music Transfer 1 by full path, Termius and Antigravity only by AUMID or a known-folder `.lnk` name.
Not read (shortcuts): `UFH\SHC` (index meaning undocumented), CloudStore (binary blobs), BAM (SYSTEM-only), jump lists, toasts; 8.3 spellings. The AUMID places
are read since 13a (next section).

## GUI
`GROUPS` has `traces` after `data`; the row name is the decoded file name, the second line the place and the value name (`traceOf` in `app.js`, ROT13 is
decoded for display only).

## By AUMID (roadmap 13a)
Windows also keeps things by a program's application ID (AUMID, `System.AppUserModel.ID`), not by its path: Termius and Antigravity left usage traces only that way.
Code: `usage.rs` (`capture_links`, `capture_aumids`, `aumid_of`, `aumid_problem`, `key_place_of`, `key_problem`, `find_keys`, `live_links`), `shortcuts.rs` (`link_facts`, `explicit_aumid`,
`set_aumid`), `Operation.aumids` (`LinkAumid { id, exe }`). Tests: `crates/core/tests/usage.rs`, the units of `usage.rs` and `shortcuts.rs`, lab scenario `registry-trail` (rule 40).

**Capture at `begin`.** The IDs come from the same folder as `Operation.links` (`own_folder_raw` with the `dir_problem` gate, so a program with an empty `InstallLocation`
works: measured, Kimi, bb, Obsidian, LM Studio, G HUB and Steam have none). `link_facts` loads each `.lnk` once (target and explicit ID, never `Resolve()`); the links are the
Start Menu (depth 4), the desktops (1) and the taskbar pins `<Roaming>\Microsoft\Internet Explorer\Quick Launch\User Pinned` (3). A link whose target is in the folder gives
`{ id, exe: target }` unless the ID is path-shaped (a backslash, or `X:`) or a browser app's (`_crx_`, `.profile.`). Electron's runtime ID `electron.app.<exe stem>` is added for an exe
that sits beside `resources\app.asar` (generic stems `app client launcher main update electron setup uninstall` are skipped; `app.asar` is only looked for, never parsed). Dedup on
(id, exe), at most 20, sorted; a failed read records nothing; package and forced operations record none. Pins feed the IDs only: `Operation.links` keeps the Start Menu and desktops.

Since 2026-12-17 the two lists share a single read at `begin`. The boundary before the pins counts successfully
loaded shortcuts, so a failed load cannot put a pin among the paths. The cap of 50 paths and the cap of 20 IDs
are applied independently after filtering and sorting. Neither the scan nor apply can reuse that snapshot as
a current list of claimants. Both ordinary operations and leftovers-only operations store the full capture
in their first save. The read-only comparison is `usage::tests::real_shortcut_loads`, with the
[measured results](research-results.md#fresh-package-and-shortcut-reads) in section 12.

**Places** (HKCU, `env.rs`: `tile_props`, `feature_usage`, `notify_settings`, `aumid_classes`).
| place | shape | what is offered |
|---|---|---|
| FeatureUsage `AppSwitched`, `ShowJumpView`, `AppBadgeUpdated`, `AppLaunch` | value name is an ID or a path (also `{known-folder GUID}\rest`) | values (a recorded ID, or a gone path inside the folder as for the other places) |
| UserAssist `...\Count` | ROT13 value name that is not a path | the value of a recorded ID |
| `Start\TileProperties` | `W~<id>` flat key; `W~D:` or `W~{guid}` root with the path split into nested keys | the key of a recorded ID; the folder-level key of the path tree (raw and each known-folder form) |
| `Notifications\Settings` | `<id>` flat key; the same path tree without `W~` | likewise |
| `Classes\AppUserModelId` | `<id>` flat key (a GUID name is none) | the key of a recorded ID |
`P~` keys (packages), `NotifyIconGeneratedAumid_*` and `Microsoft.AutoGenerated.{GUID}` are not ours. Values are never offered by a name only: an ID value needs a recorded ID.

**Rules, at scan and again at apply** (`usage::problem`, `usage::key_problem`; the shape in `safety::registry_blocks`):
1. A confirmed folder exists (else `OutsideAllowedZone`).
2. Reserved IDs are `ProtectedRegistry`: `microsoft.*`, `microsoftwindows.*`, `windows.*`, `msedge`, `microsoftedge`, a package ID (`split_aumid`), a PWA ID, `electron.app.electron`.
3. The ID is one the begin step recorded (else `OutsideAllowedZone`).
4. Every exe recorded for it is inside the folder and gone (a present one is `AppStillInstalled`, an unreadable one `Unverifiable`; `paths::look_link`).
5. No other link carries it: `Anchors.live_links` (every Start Menu, desktop and pin link, loaded on first use only) is searched for the ID, and for `electron.app.N` also for a target
   named `N`. A link whose target cannot be read, or lies outside the folder, is `SharedWithOtherApp` (fail closed); one inside the folder that is present is `AppStillInstalled`;
   the program's own leftover link (target inside the folder and gone) does not block, section C offers it.
Tree keys: the decoded path must be the folder or inside it (so `W~D:`, every ancestor and a sibling are `OutsideAllowedZone`); `registry::capture` of the subtree is capped at 5,000;
every key of the subtree that holds a value must spell a path that is gone (`AppStillInstalled`, `Unverifiable` on an unreadable one) and that no other program's folder holds
(`SharedWithOtherApp`, checked first). The folder itself counts: **a leftover install folder keeps its tile and notification trees blocked until it is removed** (remove the leftovers, then
scan again); this is the plan's rule, kept on purpose. Apply and restore need no new code: values are `Ident::Value`, keys (trees included) `Ident::Key` with the merge restore; all HKCU, no helper.

**Measured (2026-12-12, owner's machine, read only).** 153 links (Start Menu, desktops, pins), 33 with an explicit ID (12 Microsoft or Windows, 3 path-shaped, the rest vendor IDs, no ID
shared by two programs); `TileProperties` 181 keys (40 `P~`, 141 `W~`: flat IDs, `W~steam://rungameid/N` x60, path trees); FeatureUsage 4 subkeys (AppSwitched 194 values); UserAssist 96 of
511 values are ROT13 IDs; Notifications\Settings 26 keys; AppUserModelId 3 keys. `real_system_aumids` (ignored, read only): `live_links` over 153 links takes about 100 ms (debug and release
alike, COM bound), paid at `begin` once and at scan only when a recorded ID matched a value or key. One uninstall offers 3 to 8 rows (Discord 6, Kimi 6, NoHesi 6, Telegram 5, Obsidian 3).

**BAM stays out (measured 2026-12-12, read only, Medium token).** `HKLM\SYSTEM\CurrentControlSet\Services\bam\State\UserSettings` gives "Requested registry access is not allowed"; the ACL of
`bam\State` cannot be read (its parent `bam` gives Users ReadKey, so `State` has its own restrictive ACL). The window cannot read it, the helper is an administrator and not SYSTEM (that an
administrator can read or delete it is unverified), and Windows rewrites a value at the next run of any file and ages old ones out (unverified); the user never sees BAM. No probe was run
with an administrator token (not elevated, by rule). Details: docs/research-results.md section 13.

**Known limits** are `// shortcut:` comments and lines in docs/shortcuts-scan.md: the Electron ID is the exe stem (no `productName` from `app.asar`), an ID set only at run time is not
recorded, Microsoft products' own IDs are never offered, an ID another program uses without a shortcut or pin is not seen, the emptied parent keys of a tree stay, a tree with a file
still present is not offered key by key.

**GUI.** `traceOf` in `ui/app.js` knows the new places (`featureUsage`, `tiles`, `notify`, `aumidClass`; the row of a key shows the name after `W~` or the path); the Russian names are in
`S.usagePlace`; the harness shot `reviewall` shows one row per place.

## The second apply in registry-trail

The two path trees in `registry-trail` have DWORDs on the folder key and on its `labtrail.exe` child.
While the folder exists both candidates are blocked. The first apply removes the folder. The result
screen offers a [rescan](handlers.md) before any further choice. A positive hint is an upper bound.
The window promises no count. Test `reshintsb` opens the fresh review, unchecks the tile tree and checks
that only the notification tree and the new plan timestamp reach apply. The hint then clears.

**Windows Sandbox rule 52.** The fixture declares the two roots in `rescanTrees`. Rules 40 and 49 still
check the first pass. The guest checks the operation id and exact default selection after the rescan.
Only the expected HKCU paths in the 64-bit view may be unblocked and selected. An unexpected selection
stops the scenario. The guest invokes the ordinary guarded `apply` with the default selection, takes
`s4b` and restores the entire operation once. No new product switch or lab command is needed.

The host checks the original `appStillInstalled` blocks and their paths, the hint and its reset, both
new candidates and backups, and every prior item id, timestamp and status. `s4r` to `s4b` must lose
only the four keys and four values. This includes comparing all surviving objects with the previous
snapshot. The final `s5` must match `s3`. Run `lab/test-rescan-trees.ps1` for synthetic host checks.

**Run 20261217-111626 (2026-12-17).** Both `registry-trail` and `nsis-machine-svc` passed.
`registry-trail` kept its 31/31 first-pass recall and 24 first-pass removals. The second apply added
two items, removed exactly eight inventory entries and left all other entries unchanged. Restore returned
all 26 items, with no false deletions. The fixture writes the trees itself. This verifies the change
and restore of that shape, without assumptions about when Windows creates a tree.
