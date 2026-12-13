# Launcher games (roadmap 3f, Steam first)

Steam games have an Uninstall entry whose command is `"<root>\steam.exe" steam://uninstall/<appid>`. That command only asks Steam to remove the game:
`steam.exe` hands the request to the running Steam and exits (or, with no Steam running, becomes Steam and never exits). Steam deletes the game later,
in its own process. The process tree is therefore useless, and before this item three things went wrong: the scan ran before the game was gone; the
emptied entry kept the game "installed" forever (Steam empties the `Steam App <id>` key and leaves it: 53 such keys measured, and `steam.exe` always
exists); and a cold Steam made the wait run until "Не ждать дальше". Code: `crates/core/src/launcher.rs`, `kv.rs`; tests `crates/core/tests/launcher.rs`.

## Detection (`launcher::detect`, called by `ops::describe`)
- A Steam game is an entry whose exe is `steam.exe` (ASCII case-insensitive) and whose `argv` is exactly one argument `steam://uninstall/<1..10 digits>`
  (`launcher::steam_id`). Anything else keeps the old flow, byte for byte.
- The Steam root is `launch.exe.parent()` (derived, not stored). Libraries are `<root>\steamapps` plus every `path` of `libraryfolders.vdf` (new and old
  format). The game's library is the one holding `appmanifest_<id>.acf` (`AppState.appid` equal). Libraries are deduplicated by the acf's file id, so an
  8.3 or junction spelling is one library. No acf: `launch_error` `STEAM_NOT_INSTALLED`; acfs with different file ids in two libraries:
  `STEAM_AMBIGUOUS` (fail closed). `begin` refuses on a launch error, the card offers the preview and forced removal as before.
- `Launch.launcher` (`LauncherGame { kind, appId, library, installDir }`) is filled by `describe`, copied by `begin`, stored in the manifest. `installDir`
  is `<library>\common\<installdir>` and only when the acf's `installdir` is one plain component (no separators, device names, dots, trailing space).
- `kv.rs` reads all three Steam files (`appmanifest_*.acf` 64 KiB cap, `libraryfolders.vdf` and `loginusers.vdf` 256 KiB): hostile input under a folder every
  user can write. UTF-8 (BOM skipped), no NUL, depth 32, 100,000 tokens, 64 KiB per string, an explicit stack (10,000 `{` cannot overflow), first duplicate key
  wins, lookups case-insensitive. Hostile-input tests are in the module.

## State and the wait
- `launcher::state(root, id, stored_library)`: the stored library first (one stat); only when the acf is not there is the library list read, and then every
  current library is looked at. `Gone` only when no current library holds the acf (a game Steam moved to another library stays `Listed`); an unreadable
  list or a library folder that does not exist (a drive unplugged) is `Unknown`. `Listed` and `Unknown` both mean "still installed".
- `native::run_uninstaller` has a launcher branch: it starts the command, closes the handle (its exit code means nothing), records no processes, no exit
  code and `reboot_required = false` (so 1641 never stops a batch with Restart and 3010 never blocks the scan), then polls every 150 ms until the game is
  gone and its folder has settled, the user stops waiting, or the timeout (60 minutes, unchanged). Nothing is ever killed.
- `Settle`: done when the game has been `Gone` continuously and two signatures of the install folder (entries, bytes, at most 20,000 entries) taken at least
  2 s apart are equal and not truncated (a folder Steam is still deleting keeps changing; a folder with a user's mods left in it is stable), or after 10
  minutes `Gone` (`SETTLE_MAX_MS`). `Listed` or `Unknown` after `Gone` resets it. `NativeRun.launcher_gone_ms` records when the game was seen going.
- D12, the elevated cold start: an elevated process with no `steam.exe` running is refused before the launch (`STEAM_START_FIRST`), so Steam is never
  started as administrator by us (`launcher::start_refused`, a pure decision with a test; the real elevated path is only in the lab).
- Entry state (`inventory::entry_state`): key absent is `Gone`; `Listed` or `Unknown` is `Present`; `Gone` with an empty key (`registry::is_empty`) is
  `Gone`; `Gone` with a key that still has values is `Orphaned`. Operations made before this feature have no stored `launcher` and are read through their
  argv alone.
- `overall_status`: a launcher run that saw the game go never counts as a bad exit. Stopped or timed out with the game still listed is `Running`
  ("uninstaller may still be running"); gone is `AwaitingReview`.
- A window closed during the wait: `scan_leftovers` on a launcher operation with no recorded run records one (`launcher_gone_ms`) when the game has left the
  library since, then scans as usual; while the game is still listed the old error "the uninstaller has not run yet" stays. The GUI offers "Проверить
  снова" on such an operation, also from History.

## Leftovers
- The install folder (`scan::find_anchor`, D11): never derived from `launch.exe.parent()`; the InstallLocation, else the acf folder; both set and different
  is `rejected` "Steam names another folder for this game". The Steam root, a library root and a `steamapps` folder are never a program folder ("a Steam
  library folder, not a game's"). Both sources are checked against the library's other acf files: another appid naming the same folder, or an acf that cannot
  be read, rejects it. Nothing is corroborated for a launcher game (D8), so a folder's files are 45 (25 outside the zones).
- Section B (the registered icon) runs only for `<root>\steam\games\<40 hex>.ico`; the icon stays one candidate with the extra evidence.
- Own key: `AppStillInstalled` while the game is `Listed` or `Unknown`, replacing the "uninstaller exe exists" rule (steam.exe always exists). The only item
  that can be Safe is an orphaned own key with values (90, Safe); an emptied key is 60 (Review). A test pins the whole list.
- Places (`launcher::place_paths`, scan section L): exact paths, each only when it exists: `<lib>\shadercache\<id>`, `<lib>\workshop\content\<id>`,
  `<lib>\workshop\appworkshop_<id>.acf`, `<lib>\downloading\<id>`, `<lib>\temp\<id>`, and `<root>\userdata\<account>\<id>` for the signed-in account only
  (group Data). Evidence is `ExactAnchor` plus `TargetMissing` ("Steam no longer lists the game") once gone; score at most 75. A library
  reached through a junction or a short name is an alias: no places at all.
- The signed-in account (`launcher::account`): `HKCU\Software\Valve\Steam\ActiveProcess\ActiveUser` when not zero, else the `MostRecent "1"` user of
  `loginusers.vdf` (steamid64 minus 76561197960265728, a positive 32-bit number), else none (then no `userdata` is offered).
- The zone exemption (`launcher::is_place`, `is_place_shape`): a place and the game's own icon lose only `OutsideAllowedZone`, at scan, at apply (current
  account) and at restore (the shape, any account number: restore puts back what an apply took). Every other block stays (`ProtectedPath`,
  `NonCanonicalPath`, `SharedWithOtherApp`, `OtherVolume`, `TooLarge`, `Unverifiable`); a library inside Documents keeps its protected blocks.
- Saves (report only, `Plan.saves`): existing folders `Documents\<name>`, `Documents\My Games\<name>`, `Saved Games\<name>` for the name variants and the
  acf folder name (`launcher::doc_places`), and every other Steam account's `userdata\<number>\<id>` (all of them when the account is unknown); canonical, not a reparse point,
  sorted, at most 20. Never a candidate; the review shows them in a card with one "Показать в папке" button each.
- **The same list for every other program** (roadmap 13, 2026-12-12): a registry program, a Store package and a launcher game of another kind get `doc_places` of their name
  variants, minus any place equal to or inside the confirmed install folder; a forced removal gets none. The card's title is "Возможно, здесь сохранения игры" for a Steam game and
  "Возможно, здесь ваши файлы этой программы" otherwise (`S.yourFilesTitle`; the GUI tells them by the launch kind). Measured on the owner's machine: 6 places for 5 programs
  (Assetto Corsa, MOZA Pit House, ShareX, kimi, steamvr), one wrong (`Documents\ChatGPT` is the user's own project): it is a prompt to look, never a claim of ownership.

## Measurements (read only, 2026-12-09, the owner's machine)
- 65 `Steam App <id>` keys (64-bit view, HKLM): 12 named, 53 empty (0 values, 0 subkeys). All 12 commands have the exact shape above; none in the bare
  `steam://` form. 10 of 12 have `InstallLocation` = `<lib>\steamapps\common\<installdir>`, 2 are empty. DisplayIcon is `<root>\steam\games\<40 hex>.ico`.
- `D:\3Steam`: `libraryfolders.vdf` 573 B (new format; its `apps` list lags, the acf is the truth), 14 acf files (657 to 2091 B), all parse. Two acfs have
  no Uninstall entry (228980 and 4099820, a live app). Real check `real_system_steam` (ignored test): 12 of 12 detected, all `Listed`, account 197977735.
- Remnants of uninstalled games: 5 orphan folders under `common` (3 trees of empty folders, 2 with user-added files), 8 empty orphan `shadercache` folders,
  1 orphan Workshop folder plus record; 49 of 61 `userdata\<account>\<id>` folders belong to games not installed. Steam's shortcuts are `.url` files, all
  13 belong to installed games. Every path is on `D:`: the leftovers there were Blocked `OtherVolume` when this was measured (the quarantine lives on `C:`); since D2 they are deleted without a copy (docs/safety.md "Deletion without a copy").
- Not measured: what Steam Cloud does after `userdata\<id>` is removed and restored; whether Steam ever writes `steam.exe` as an icon. Both are in
  docs/manual-checks.md.

## Other launchers (none installed here, so nothing is measured; one roadmap row each, measure first)
Epic (3f-2: games usually have no Uninstall entry; a new program source from `Data\Manifests\*.item`), Ubisoft Connect (3f-3: likely the Steam pattern),
EA app (3f-4), Battle.net (3f-5, protobuf `product.db`), GOG Galaxy (3f-6: its games usually have their own Inno uninstaller, which the tree wait handles).
The code keeps one `LauncherKind` enum and a `match` in `detect`, `state` and `place_paths`; no trait until a second kind exists. A later kind read by this
build is `Unknown`: counts as installed, no places.

## Lab (`steam-handoff`, `steam-cold`, see docs/lab.md)
`lab/apps/fakesteam.cs` (built into `fakesteam.exe`) plays Steam. `-install` lays out `C:\LabSteam` (root library, control game 4343, the account folders)
and `C:\LabLib2` (game 4242 with its shader cache, Workshop files, icon, a user's `ReShade.log`), the HKLM `Steam App` keys, `ActiveUser` 12345 and
`Documents\My Games\Lab Game\save.sav`. `-client` stays resident and removes game 4242 five seconds after a request (files except `ReShade.log`, the acf, the
key's values; the key stays). `steam://uninstall/<id>` with a client running writes the request and exits (the hand-off); with none it becomes the client.
`steam-handoff` starts the client before `s1` (scenario key `launcher: { client: true }`) and expects: the wait saw the game go, `plan.saves` names the Documents
folder and the other account's folder and neither is a candidate, only the orphaned key could be preselected, 7 of 7 owned objects found, controls intact.
`steam-cold` (scenario key `expectLaunchRefusal`) has no client: the elevated guest must be refused with `STEAM_START_FIRST`, no `steam.exe` started, nothing changed.
Run 20261209-192755 (2026-12-09): both PASS. `steam-handoff`: the hand-off returned at once and the wait saw the game go about 7 s after `begin`
(the client's 5 s delay plus settling); 6 of 6 leftovers found, 0 false deletions, restore ok, 2 save folders reported and not offered, nothing preselected
(the fake client empties the key, so the key is `Gone`, not an orphan with values). Two lab fixes on the way (docs/bugs-lab.md): app ids with spaces
were split by `Start-Process`, and the game's acf was missing from the scenario's `owned` list.

## Shortcuts (every one is a `// shortcut:` comment; the list is also in docs/shortcuts-scan.md "Launchers")
1. The bare `steam://uninstall/<id>` form (no exe) is not supported (none measured); resolve `steam.exe` from the Steam registry key if one shows up.
2. A cancel in Steam's own dialog is not seen: the wait runs until "Не ждать дальше" or the timeout; upgrade if Steam exposes the dialog's result.
3. Completion is the acf plus a stable folder, not Steam's own "uninstalled" event; upgrade if a run shows the scan racing Steam's deletion.
4. An elevated process with Steam not running is refused instead of starting Steam unelevated; upgrade with a de-elevated launch.
5. Operations made before this feature get the key and the install folder only, no Steam places.
6. Steam's `.url` shortcuts (none belongs to a removed game here), `compatdata` (Proton, Linux only) and other games' stale empty keys (roadmap 3j) are not offered.
7. Saves are found by name and for launcher games only; extend to every program if users ask.
8. Other drives: leftovers on another local NTFS drive are deleted without a copy (no undo); other kinds of drive stay Blocked `OtherVolume` until per-volume backups exist.
9. The lab has no unelevated cold run (the guest driver is elevated): the cold wait is proven by the core test, the elevated refusal by `steam-cold`.
