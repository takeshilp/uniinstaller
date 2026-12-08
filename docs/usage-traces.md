# Usage traces (roadmap row 13, partly built)

## What it is
After an uninstall Windows still remembers that the program's files were started: the MuiCache names, the Compatibility Assistant store, AppCompat Layers
flags and the UserAssist counters. The scan offers those values in its own group "Следы использования", **values only, never preselected**. A value is
offered only when its own encoding decodes to the exact path of a file inside the confirmed folder of the program that is gone now.
Code: `crates/core/src/usage.rs` (`place_of`, `path_of`, `find`, `problem`, `rot13`), section K4 of `scan.rs`, `safety::registry_blocks` (the shape),
`Group::Traces`. Tests: `crates/core/tests/usage.rs`, unit tests in `usage.rs`.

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
(`symlink_metadata` NotFound; present = `AppStillInstalled`, other errors `Unverifiable`). `find` keeps at most 5,000 values read per place and 300 kept.
Apply is the ordinary registry value delete with a backup (`Ident::Value`); restore writes the value back only into an existing key and only when absent
(a missing place is a `Conflict`). HKLM Layers values need administrator rights like every HKLM value.

## Shortcut paths at begin (`Operation.links`)
UserAssist often names a shortcut, not the exe (`{Programs known folder}\Vendor\App.lnk`), and the Programs folder is not the program's folder. So `ops::begin`
records the Start Menu and desktop shortcuts that point into a confirmed `InstallLocation` (`scan::links_into`, the same read as scan section C; the folder
must pass `dir_problem`; at most 50, sorted, no duplicates; a failed read records none and never fails `begin`; package and forced operations record none)
into `Operation.links`. A UserAssist value whose decoded path equals one of them (`norm`, case-insensitive) and whose shortcut is gone now is a trace, with
the same rules as above (`usage::find` in the scan, `usage::problem` again at apply through `Anchors.links`, which carries the list; a preview has none).
A shortcut that is back blocks `AppStillInstalled`. MuiCache, the Compatibility Assistant store and Layers are not matched this way (they hold exe paths).
The field is additive (`serde(default, skip_serializing_if)`), see docs/architecture.md. Tests: `crates/core/tests/usage.rs` (`links_are_recorded_at_begin`,
`userassist_by_recorded_link_is_offered`, `link_still_present_blocks`, `manifest_without_links_is_byte_identical`).

## Measured (2026-12-07, owner's machine, read only)
MuiCache 762 values (Termius 2, Antigravity 2, Delegator 1); Compatibility Assistant 211 (Termius 1, Antigravity 1, Music Transfer 1); Layers HKCU 0,
HKLM 1; UserAssist: Delegator 1 and Music Transfer 1 by full path, Termius and Antigravity only by AUMID or a known-folder `.lnk` name.
Not read (shortcuts): `UFH\SHC` (index meaning undocumented), `Start\TileProperties` and `FeatureUsage` (AUMID only), CloudStore (binary blobs), BAM
(SYSTEM-only), Notifications settings, jump lists, toasts; AUMID-named UserAssist values; 8.3 spellings.

## GUI
`GROUPS` has `traces` after `data`; the row name is the decoded file name, the second line the place and the value name (`traceOf` in `app.js`, ROT13 is
decoded for display only).
