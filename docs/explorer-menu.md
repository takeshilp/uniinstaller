# Explorer context menu (roadmap 3g, stage 1)

"Удалить через Uninstaller" in the classic Explorer menu (Windows 11: under "Показать дополнительные параметры") on `.exe`, `.lnk` and folders. A click starts
`uniinstaller.exe --open-path "<path>"`. The path goes to a window of ours that is already open, or to a new one, and is mapped like a dropped file (docs/window-pick.md):
a card, an answer screen, or the forced-removal confirmation bound by `finder_force(seq)`. The path is untrusted input: it only opens a view, it never acts.
Stage 2 (`IExplorerCommand` in a signed sparse package, the top-level Windows 11 menu) is out: it waits for the owner's signing decision (docs/next-plan.md, owner decisions).

Code: `crates/core/src/open.rs` (command line, frame, peer check, server, client, verb keys), `src-tauri/src/finder.rs` (`store`, `accept`, `on_open`, `OpenPending`),
`src-tauri/src/main.rs` (`main` order, `explorer_menu`, `explorer_menu_set`), `src-tauri/nsis/hooks.nsh` (installer), `ui/app.js` (settings group, `finder-open`).
Tests: `crates/core/tests/open.rs`, the unit tests of `open.rs`, `crates/core/tests/finder.rs`, `src-tauri` (`nsis_hooks_match_the_core`, the finder store test), harness self-tests
`menusb` and `findersb`. Lab: scenarios `menu-probe` (S0) and `own-menu`.

## S0 result: the key set (lab run 20261211-211626, PASS)
`menu-probe` writes probe verbs under the guest's own `HKCU\Software\Classes` and reads the menu the way Explorer builds it (`Shell.Application` `Verbs()`), then runs
each verb with `DoIt()` and records the `%1` it got. Four key sets, items `.exe`, `.lnk` (to that exe), a folder and odd names:

| set | keys | `.exe` | `.lnk` | folder | notes |
|---|---|---|---|---|---|
| a | `exefile` + `lnkfile` + `Directory` | 1 | 1 (`%1` = the `.lnk` itself) | 1 | chosen |
| b1 | as a, `AppliesTo` = `System.ItemType:<>".lnk"` on `exefile` | **0** | 1 | 1 | the filter hides the item on the `.exe` itself |
| b2 | as a, `AppliesTo` = `NOT System.FileExtension:=".lnk"` on `exefile` | **0** | 1 | 1 | same |
| c | `exefile` + `Directory` (no `lnkfile`) | 1 | 1 (`%1` = the **target** exe) | 1 | the shell merges the target's class verbs into a shortcut's menu |

So the critic's worry was right: without `lnkfile` a shortcut shows the `exefile` item with the target's path (and `AppliesTo` is no way out: it hides the item on the `.exe`
too). With `lnkfile` in the set the shell shows only that class's item on a shortcut: exactly one item per kind, and the path is the shortcut's. **`PROGIDS = exefile, lnkfile, Directory`, no `AppliesTo`.**
Also measured: `MultiSelectModel = Single` hides the item when two files are selected (0 items; without the value 1 item). A fresh guest has `exefile\shell` = `open, runas, runasuser`,
no `lnkfile\shell`, `Directory\shell` = `cmd, find, Powershell, UpdateEncryptionSettings`.
`%1` for odd paths:
- a folder reached by its 8.3 parent (`C:\probe\LONGFO~1`) arrives as its **long** name (`C:\probe\Long Folder Name`);
- a path over 260 characters (273 here, 8.3 names existing) arrives **8.3-shortened** (`C:\probe\PPPPPP~1\PPPPPP~1\PPPPPP~1\PPPPPP~1\LEAF-Q~1`), so the finder gets a short form: it resolves it
  like any path (or answers `Gone`); what Explorer passes when the volume has no short names was not measured;
- Cyrillic and emoji names: the probe command used `cmd` with `chcp 65001` and wrote garbage (`cmd` re-encodes), so the delivery of non-ASCII names is **not** measured here. The app reads
  `args_os` (UTF-16) and the lab step 5 hands over a Cyrillic path end to end; the owner's manual check covers it on a real Explorer.
- `Icon` quoting is not observable through `Verbs()`: `"<exe>",0` is written as every installer writes it; the owner's check looks at the icon.
Probe quirk: `DoIt()` runs the command with the caller's token; every line of `probe-hits.txt` was written by a `cmd` child.

## The keys
Per class `<class>\shell\Uniinstaller` under `HKCU\Software\Classes` (the 64-bit view; HKCU `Software\Classes` is one key for both views):
`(default)` = `Удалить через Uninstaller` (`VERB_TEXT`), `Icon` = `"<exe>",0`, `MultiSelectModel` = `Single`, and `command\(default)` = `"<exe>" --open-path "%1"`.
The verb text is a Rust constant and an NSIS literal; a test (`nsis_hooks_match_the_core`) keeps them equal (it is a registry value, not page text, so it is not in `ui/strings.js`).

States (`open::menu_state`, read only): `On` = all three keys exist, each has `MultiSelectModel=Single`,
every command has exactly the shape `"<x>" --open-path "%1"` and `<x>` is this program file;
`Off` = none exists; `Other` = anything else (a key missing, another shape, another file: a portable copy, an older install folder). Files are compared canonically
(`paths::canonical`, lower case): NSIS writes `$INSTDIR` as it got it, and a junction, an 8.3 name or `subst` must not read as `Other`.
`open::menu_set(env, exe, on)`: `ops::guard(env)` first (a debug build outside a sandbox refuses, and so does an elevated process without the protected store); `exe` must be absolute,
valid Unicode and have no `"`. On writes all keys (idempotent, it repairs `Other`) and deletes the marker value; Off deletes the three verb keys (missing is fine) and writes the marker.
Parent keys (`exefile`, `shell`) are never deleted. The sandbox places are `MenuClasses` and `MenuMarker` under the test key (`Env.menu`).

## The off marker and the update paths
`ExplorerMenu` = DWORD 0 lives in `HKCU\Software\github\Uniinstaller`. The [NSIS template](windows-identity.md) builds
`MANUPRODUCTKEY` from the second identifier segment (`github`) and the original `INSTALLIDENTITY`. A Rust test binds this path to the core. On = the verb keys exist (no marker). Off = keys deleted and marker 0. Our NSIS script never touches the marker;
Tauri removes the key only with the "delete app data" box (`$DeleteAppDataCheckboxState = 1`, never set by a silent uninstall). So:
- auto update (`/UPDATE`): `POSTUNINSTALL` keeps the keys (`$UpdateMode = 1`), `POSTINSTALL` rewrites them unless the marker is 0 (the path may have changed);
- manual upgrade with "uninstall first" (old `uninstall.exe` without `/UPDATE`): the keys are deleted, the new install rewrites them unless the marker is 0;
- a silent full uninstall plus reinstall keeps "off"; only a full uninstall with "delete app data" forgets it;
- users updating from 0.5 get the menu (no marker: written at install);
- `hooks.nsh` is UTF-8 with a BOM (NSIS reads the Cyrillic text so), starts with an `!error` unless `INSTALLMODE` is `currentUser` (it writes HKCU only), and has no `Var`, no `PREINSTALL`.
`tauri.conf.json`: `bundle.windows.nsis.installerHooks = "nsis/hooks.nsh"`. The generated `installer.nsi` includes it; the test also checks the config has `installMode: currentUser`, no `publisher`
(a publisher would change `MANUFACTURER` and so the marker's key) and the `github` identifier segment.

## The command line and the hand-off
`main` handles non-window modes first, checks the environment and parses `open_values(args_os)`. `open::route` claims
the first pipe instance before constructing the WebView. Of two simultaneous cold Explorer opens, the first process
to claim the pipe serves it. The other can send exactly one path and exit with code 0 only after acknowledgment.
A normal second window or a failed hand-off starts independently and tries to take over every 500 ms after the owner
exits. It never resends a path. Every attempt uses the same peer rules and first-instance flag.

`finder::opening` retains one selection during startup. A newer click replaces the earlier selection.
After installing the event listener the page calls `finder_ready`. Taking the pending target and enabling live
delivery happen under one lock. A reload cannot replay the initial path. Once ready, the ordinary busy and
navigation rules apply. An unlisted path needs another user action before the forced-removal confirmation.

`updates::relaunch_env` keeps only the program name in Tauri's managed argument list. The Windows updater reads this
list for the NSIS relaunch. The command-line parser still sees the original arguments once. Neither an Explorer path
nor an input resembling an installer option reaches the next process. Update consent, package comparison and
signature checks are unchanged.
`std::env::args()` panics on a non-Unicode argument (NTFS allows an unpaired surrogate in a name), so `args_os` is a must. `open_values` takes `args[1] == "--open-path"` exactly
(`--OPEN-PATH` and any other position are an ordinary start) and every value after it untouched: no trimming, no working directory, no expansion. Relative paths, `%1`, `C:"`, UNC,
`\\?\` and nonexistent paths go to `finder::from_paths` unchanged; it refuses non-absolute and network paths and junctions (`Refused BadPath`), answers `Gone` for a missing path and
`NotProgram` for zero or several. **New:** `finder::from_path` refuses a path that is not valid Unicode (`Refused BadPath`, "not valid Unicode", facts without a path), because
`Forced.picked: PathBuf` would fail to serialize.

Pipe name: `uniinstaller-open-v1-<sid>-<session>-<level>-<mode>`; `level` is `med` or `high` (the process's own integrity RID, 12288 and up is `high`); `mode` is `real` (release), `dev` (a debug
build on the real system) or `sb<16 hex of sha256(norm(data_dir))>` (a sandbox: two sandboxes never meet). The name is predictable, so it proves nothing: both ends check the other by token.
- **Peer check** (`check_peer`, one pure function with a table test): same SID, same session, same integrity level, same canonical program file. A portable copy, a dev build or another
  account's process is another program. A token that cannot be read is a refusal (a process of a higher level cannot be opened by a lower one).
- **Portable copy** (docs/portable.md): a marker file `portable` beside the exe turns the whole feature off for that copy. No pipe server and no hand-off, the switch is disabled (`menu_why` answers `portable`, the page shows "в переносной версии меню не добавляется") and `open::menu_set` returns `MENU_PORTABLE` in both directions: a verb pointing at a stick would dangle, and "off" from a portable copy would delete the keys of the installed copy.
- **Server** (`serve`, also used by `start_server` in tests). The first instance (`FILE_FLAG_FIRST_PIPE_INSTANCE`)
  accepts local clients only, SDDL SYSTEM + this account, and reuses the same instance for every client.
  Per client, `ConnectNamedPipe` (535 is fine) -> client pid and session ->
  `check_peer` (a refused client is dropped before a byte is read, so a foreign or low-integrity reader cannot hold the instance) -> `read_frame` (4-byte length + UTF-16LE body,
  at most `MAX_OPEN` = 65534 bytes; empty, odd length, a NUL unit, over the cap: refused) -> `on_path` -> one byte `1` -> wait for the client to close -> `DisconnectNamedPipe`. A watchdog thread
  cancels the server thread's pending I/O (`CancelSynchronousIo`) when one exchange passes 2 s (`EXCHANGE`); the client is disconnected and the next one served.
- **Client** (`hand_off`): open (`ERROR_PIPE_BUSY`: one `WaitNamedPipeW` within the bound; not found: `false` at once) -> server pid and session -> `check_peer` against the server's token and
  `GetNamedPipeServerSessionId` -> only then `AllowSetForegroundWindow(pid)` -> write the frame and read the reply byte on a thread, bounded by `recv_timeout` -> `true` only on `1`.
  Every other outcome is `false` and the caller opens its own window (never a lost click, never a leaked path). Bound 3 s (`HAND_OFF_BOUND`).
- **Window side** (`finder::on_open`): while the picker or a mapping runs (`FinderBusy`) the window is not touched at all (no restore, no focus: the overlay's focus protocol owns it), only the
  busy toast. Otherwise the window is restored (unminimize, show, focus) and `accept` stores the path in `FinderSlot.dropped` (replacing an older one) and emits `finder-open`.
  The page takes it only on a screen that can (`takesPath`: the programs list, the finder answer and window list; not busy, no dialog); elsewhere a toast
  "Путь из меню Проводника не открыт: закончите текущее действие и выберите пункт ещё раз." and `finder_forget`: a hand-off never replaces a card, a confirmation, a running operation, a modal
  or the picker, and is never queued.
- **Elevated windows:** an elevated window serves the `high` name; only high-integrity clients reach it (the lab guest runs with UAC off). A normal Explorer click is `med` and never reaches an
  elevated window: it starts a normal window of its own. A path is accepted in an elevated window (unlike a drop, UIPI does not matter here).

## The hang and the startup watchdog (`src-tauri/src/watchdog.rs`)
The GUI starts the watchdog after the non-window modes and the Explorer hand-off have returned.
It calls `tauri::webview_version()` before creating the window. A missing or unreadable runtime gets one native Russian
dialog with recovery instructions. This avoids Tauri's blocking English dialog followed by a second, misleading timeout.
The app uses the system loader without trying alternate directories. The guest-only workaround is documented in [the lab notes](bugs-lab-scenarios.md#webview2-in-windows-sandbox).

The watchdog waits on a channel for up to 30 seconds, including the version probe and the window build.
The installed app signals readiness in `setup`. A portable copy signals it only after building its own window.
An explicit failure sends the message to the same thread, so at most one topmost `MessageBoxW` appears.
After it closes the process exits with 3 for a timeout or installed startup failure, or 4 for a portable startup failure.
A successful start while the timeout box was open keeps the app running. The unit tests cover both late outcomes.
All messages come from `nativeStartup` in `ui/strings.js` at build time.

A second Explorer click before the window is ready can still start a separate process with its own box.
See [the remaining limit](shortcuts-gui.md).

## The switch (settings popover)
Group "Меню Проводника": checkbox "Пункт «Удалить через Uninstaller» в меню файлов и папок", the Windows 11 note, a warning strip with "Исправить" when the state is `Other`, a danger strip with the
error, the reason when it cannot be changed. The markup is built only from `state.info.menu` (what the core answered last) and the box is set from it again after every answer, so a refused change never
leaves it ticked; focus stays on the box. `explorer_menu_set(on)` answers the state read back. It is refused with `MENU_OTHER_USER` when the window has administrator rights from another
account (its HKCU is not the menu the user sees): `menu_why` compares the user SID of this process with that of the process that owns `GetShellWindow()` (no shell window counts as another user).
A debug build outside a sandbox shows "Недоступно в отладочной сборке" (`can = false`, the guard refuses too). Decision 4 of the plan.
The forced-removal confirmation shows the picked path and folder with `vis()` (bidi characters marked): a path from another process can carry them.

## Threat model
`--open-path` and the pipe carry only a path. The client hands off only to a server of the same user, session, integrity level and program file, and passes the foreground right only after that check; the
server accepts only such clients, drops any other at once and bounds every exchange to 2 s. A squatted or spoofed name means "open own window", never a lost click or a leaked path. The path goes
through `from_paths` (valid Unicode, local absolute, no network, no junction) and is only mapped; a forced removal still needs `finder_force(seq)` and the user's confirmation. Same-user code at the
same level could already run the uninstaller itself (docs/elevation.md). Nothing is written to HKCU from a debug build outside a sandbox (`ops::guard`), by an elevated window of another account, or by
tests outside the sandbox roots.

## Tests (what proves what)
- `open.rs` unit tests: `open_values` (none, one, zero, two, `%1`, `C:"`, unpaired surrogate, not first, `--OPEN-PATH`), frame round trip and refusals (Cyrillic, emoji, surrogate, 32767 units; empty, odd, NUL, 32768),
  `check_peer` table, `pipe_name` (modes, levels, sessions, two sandbox roots, length).
- `tests/open.rs`: the keys on the fixture sandbox (exact values, twice is identical, `Other` and repair, a junction spelling is `On`, off and the marker, the guard on a non-sandbox `Env`, bad program paths) and the
  pipe live in one process (path arrives exactly; no server is `false` in under 500 ms; a client that leaves at once, a bad frame, a silent client cut by the watchdog and the next served within 2 s plus margin;
  the reply read by every client in 50 runs; a second server of the same name fails; both ends refuse a stranger). CI is elevated, so the tests use the process's own level and never assume medium.
- `tests/finder.rs`: a non-Unicode path is refused and serializes; odd values.
- `tests/open_handoff.rs` starts separate processes of the same test executable, races two cold paths and exercises
  takeover by an independent window after the serving process exits.
- `src-tauri` checks the finder store, one-time startup selection, stale generations, relaunch arguments and
  `nsis_hooks_match_the_core`. A seeded debug run also checked cold and warm opens, takeover, refusal on a different
  tab, page reload and a clean start. A real signed update and the Windows Sandbox installer flow remain release checks.
- Harness: `menusb` (10 checks: the group, off and on, a refusal, `Other` and the fix button, no rights) and `findersb` (+3: open on the list maps, open on a card toasts and forgets, open while the picker
  runs shows the busy toast); shots `popmenu`, `popmenuother`, `popmenuacct`, `popmenudebug`, `finderopensb`.
- Not run by an agent: the lab scenario `own-menu` and the owner's checks below.

## Lab
- `menu-probe` (S0, above): `lab/guest/menu-probe.ps1`, analyzer rule 31.
- `own-menu`: `lab/build.ps1 -OwnSetup` (lab.ps1 passes it when the scenario is run) builds the product's own installer with `npm.cmd run tauri build -- --bundles nsis --config target\lab\tauri-lab.json`
  (`createUpdaterArtifacts: false`, so no signing key; any `TAURI_SIGNING_PRIVATE_KEY*` is removed from the process environment; the script never reads `~/.tauri`) into `target\lab\build\own-setup.exe`.
  `lab/guest/own-menu.ps1` (analyzer rule 32) runs it in the guest: (1) `/S` writes the key set (values, command) and the shell shows one item on `.exe`, `.lnk` and a folder; (2) off as the GUI does it, then
  `/S /UPDATE`: still off; (3) `uninstall.exe /S _?=<dir>` keeps the marker and a reinstall stays off; (3b) a second `/S` over the install (the manual upgrade path) stays off; (4) no marker and a command pointing at
  `C:\nowhere.exe`, `/S /UPDATE` rewrites every key; (5) the first window serves the `high` pipe, `uniinstaller.exe --open-path "C:\probe\x.exe"` exits 0 within 5 s and no new process remains, the same with a Cyrillic name;
  (6) `uninstall.exe /S /UPDATE` keeps the keys, `/S` installs again, `uninstall.exe /S` removes the key set and nothing else of ours under `shell`. Only the windows the step started are stopped, by pid.
  Step 5a first uses a missing browser directory for a single child. It checks one visible `Uninstaller` error dialog
  with the Russian WebView2 message, dismisses that child's box and requires exit 3.
  Step 5 starts the real window with `Win32_Process.Create` (up to 90 seconds). If no pipe appears it records the windows,
  WebView2 processes, registration, profile, crash reports, events and app log, then retries once with `Start-Process` (45 seconds).
  The serving PID must have a main window and a request from the page for `app_info`. Both the plain and Cyrillic hand-offs are required.
  Each child has an 8 second hard bound. The hand-off client uses the ordinary environment even if the server needed the guest runtime workaround.
  Rule 32 requires all 12 rows, with no gaps. The original two missing hand-offs and the guest fix are in [the lab notes](bugs-lab-scenarios.md#webview2-in-windows-sandbox).
  Normal runs do not set `UNIINSTALLER_LAB` and write no lab log. Use `cargo test -p uni-core --test open` for the pipe and peer logic.

## Owner's manual checks (real machine, installed release; never by an agent)
See `docs/manual-checks.md`, "Explorer menu".

## Shortcuts
See `docs/shortcuts-gui.md`, "Explorer menu".
