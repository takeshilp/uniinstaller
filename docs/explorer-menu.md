# Explorer context menu (roadmap 3g, stage 1)

"Удалить через Uniinstaller" in the classic Explorer menu (Windows 11: under "Показать дополнительные параметры") on `.exe`, `.lnk` and folders. A click starts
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
`(default)` = `Удалить через Uniinstaller` (`VERB_TEXT`), `Icon` = `"<exe>",0`, `MultiSelectModel` = `Single`, and `command\(default)` = `"<exe>" --open-path "%1"`.
The verb text is a Rust constant and an NSIS literal; a test (`nsis_hooks_match_the_core`) keeps them equal (it is a registry value, not page text, so it is not in `ui/strings.js`).

States (`open::menu_state`, read only): `On` = all three keys exist, every command has exactly the shape `"<x>" --open-path "%1"` and `<x>` is this program file;
`Off` = none exists; `Other` = anything else (a key missing, another shape, another file: a portable copy, an older install folder). Files are compared canonically
(`paths::canonical`, lower case): NSIS writes `$INSTDIR` as it got it, and a junction, an 8.3 name or `subst` must not read as `Other`.
`open::menu_set(env, exe, on)`: `ops::guard(env)` first (a debug build outside a sandbox refuses, and so does an elevated process without the protected store); `exe` must be absolute,
valid Unicode and have no `"`. On writes all keys (idempotent, it repairs `Other`) and deletes the marker value; Off deletes the three verb keys (missing is fine) and writes the marker.
Parent keys (`exefile`, `shell`) are never deleted. The sandbox places are `MenuClasses` and `MenuMarker` under the test key (`Env.menu`).

## The off marker and the update paths
`ExplorerMenu` = DWORD 0 in `HKCU\Software\github\Uniinstaller` is Tauri's own product key (`MANUPRODUCTKEY`: `MANUFACTURER` is the second segment of the identifier, `github`, and
the product name; a test keeps the Rust path equal to what the config gives). On = the verb keys exist (no marker). Off = keys deleted and marker 0. Our NSIS script never touches the marker;
Tauri removes the key only with the "delete app data" box (`$DeleteAppDataCheckboxState = 1`, never set by a silent uninstall). So:
- auto update (`/UPDATE`): `POSTUNINSTALL` keeps the keys (`$UpdateMode = 1`), `POSTINSTALL` rewrites them unless the marker is 0 (the path may have changed);
- manual upgrade with "uninstall first" (old `uninstall.exe` without `/UPDATE`): the keys are deleted, the new install rewrites them unless the marker is 0;
- a silent full uninstall plus reinstall keeps "off"; only a full uninstall with "delete app data" forgets it;
- users updating from 0.5 get the menu (no marker: written at install);
- `hooks.nsh` is UTF-8 with a BOM (NSIS reads the Cyrillic text so), starts with an `!error` unless `INSTALLMODE` is `currentUser` (it writes HKCU only), and has no `Var`, no `PREINSTALL`.
`tauri.conf.json`: `bundle.windows.nsis.installerHooks = "nsis/hooks.nsh"`. The generated `installer.nsi` includes it; the test also checks the config has `installMode: currentUser`, no `publisher`
(a publisher would change `MANUFACTURER` and so the marker's key) and the `github` identifier segment.

## The command line and the hand-off
`main` order: `--helper` (arguments converted as before, a non-Unicode argument fails closed with exit 2) -> `Env::from_process_env` -> `open_values(args_os)` -> own `Peer` ->
if exactly one value, `hand_off(pipe_name(..), .., 3 s)`; `true` ends the process with exit code 0. Otherwise the window is built with the values preset in `FinderSlot.dropped` and
`OpenPending`, and the page maps them once at start (`app_info.openPending`). The window then serves the pipe on a thread.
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
- **Server** (`start_server`): the pipe is created at once, first of its name (`FILE_FLAG_FIRST_PIPE_INSTANCE`), local clients only, SDDL SYSTEM + this account, one instance reused for every client
  (no gap for a squatter). If the name is taken, `start_server` fails and this window simply does not serve. Per client: `ConnectNamedPipe` (535 is fine) -> client pid and session ->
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
Found by the lab `own-menu` (docs/bugs-lab-scenarios.md): where WebView2 never comes up, Tauri builds the configured window before the `setup` hook and wry waits for the environment with no timeout,
so the process stays alive with no window, no message, and (the pipe is created in `setup`) no hand-off. Every Explorer click then started one more such process.
- `main()` starts a watchdog thread just before the Tauri builder (the GUI path only: `--helper` and the hand-off client leave earlier). `setup` sets a flag at its top.
- If the flag is not set within 30 s (`TIMEOUT`: a cold WebView2 start on a slow machine takes seconds, so 30 s is not a slow start), the thread shows a native `MessageBoxW` (title "Uniinstaller", error icon, topmost, no owner window) with
  `MESSAGE` (Russian: the window did not open in 30 s, WebView2 looks broken, reinstall the WebView2 Runtime from Microsoft's site and start again), and after the box is closed the process exits with code 3 (`EXIT_CODE`), unless `setup` ran while the box was open (a slow WebView2 that did come up): then the process stays.
  If `setup` ran, the thread ends quietly. `watch(flag, timeout, callback)` takes the timeout and the callback so the timing is unit-tested (the callback runs only when the flag stays unset).
- `MESSAGE` is the one native-only string: it is shown before any webview exists, so `ui/strings.js` cannot serve it (docs/ui.md).
- Lab: with `UNIINSTALLER_LAB` set the firing is also written to the lab log. In the guest the box appears in step 5 (nobody clicks it): the step's detail lists the top-level windows of the first window's
  process (title, class `#32770` for a message box) so the run proves the watchdog fired. The gap rule is unchanged (no `EBWebView` folder and no `msedgewebview2` process).
- Remaining limit (`// shortcut:` in `watchdog.rs`, docs/shortcuts-gui.md): while a box is open, a later menu click starts another process that waits and shows its own box after 30 s.
  The component test is the watchdog unit test; the box text is checked by the lab run (it is not clicked), not by the owner.

## The switch (settings popover)
Group "Меню Проводника": checkbox "Пункт «Удалить через Uniinstaller» в меню файлов и папок", the Windows 11 note, a warning strip with "Исправить" when the state is `Other`, a danger strip with the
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
- `src-tauri`: the finder store (busy stores nothing, the last accept wins), `nsis_hooks_match_the_core`.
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
  Risk: a guest without the WebView2 runtime makes the installer or the window fail (there is no network in the sandbox); then step 1 or 5 fails and says so.
  First run 20261211-214321: steps 1 to 4 and 6 PASS (9 of 11); step 5 FAILED, no pipe within 20 s, and the Cyrillic step then waited 5 min for a second window that had opened itself.
  The code path was read for an elevated, high-integrity guest token (RID 12288 maps to `high` on both ends, the pipe DACL names SYSTEM and the user SID only, no explicit label,
  the exe is compared canonical on both sides) and no cause was found, so the step now diagnoses itself: on a missing pipe it records whether the first window is alive (exit code),
  its `msedgewebview2` children, the WebView2 runtime version (EdgeUpdate client in HKLM WOW6432Node and HKCU), the pipes with "niinstaller" in the name, and the app's own log.
  With `UNIINSTALLER_LAB` set (the guest only) the app appends lines to `%TEMP%\uniinstaller-lab.log`: the peer read, the pipe name, `stores` done, `setup entered`, the `start_server` result, a panic.
  A missing "setup entered" means the window never got built (WebView2); a `start_server` error names the pipe failure. The second process is bounded (8 s, killed by its id) and the Cyrillic step
  reports "skipped: no hand-off" when the first failed. Normal runs never set the variable and write nothing.
  Second run 20261211-215454: still no pipe; the first window alive, no `msedgewebview2` child, the runtime registered (157), the app log ends at `stores done` with no `setup entered`:
  Tauri builds the config windows before the setup hook and wry waits for the WebView2 environment without a timeout, so the process hangs creating the WebView2 browser process. Suspect: the
  known trap of docs/bugs-ui.md "Black window" (a GUI started by `Start-Process` from PowerShell gets a crashing WebView2). This was the first lab scenario that starts the GUI at all.
  Third run (lab script only): step 5 starts the first window through `Win32_Process.Create` (the way an Explorer click starts a program), waits up to 90 s for the pipe and records the seconds
  to the pipe; with no pipe it records the diagnosis (WebView2 processes with start times, the window handle and `Responding`, sessions of the window and of the runner, the `EBWebView` and
  `Crashpad\reports` folders, dumps copied to `C:\out\own-menu-crash`, the last Application Error and Windows Error Reporting events, the app log), stops that pid and retries once with
  `Start-Process` for 30 s to compare. The detail names the start method that produced a pipe. The second process is started as before (8 s bound).
  Runs 20261211-220039 and -220345 (the second with the virtual GPU, `lab.ps1 -VGpu`): no pipe by either method; the first window alive and responding, no `msedgewebview2` process, no `EBWebView` folder, no dump, no event.
  WebView2 never starts in the guest, so the hand-off to a running window cannot be verified in the lab. The two rows are now a known gap ("not verifiable: WebView2 did not start in the guest") only while that
  precondition is measured (no `EBWebView` folder and no `msedgewebview2` process); if WebView2 did start and there is still no pipe, they fail. Rule 32 lists the gap and does not fail the verdict (docs/bugs-lab-scenarios.md).
  The hand-off to a running window (a normal and an elevated window, a Cyrillic name) is an owner's manual check. The pipe and peer logic is covered by `cargo test -p uni-core --test open`.

## Owner's manual checks (real machine, installed release; never by an agent)
See `docs/manual-checks.md`, "Explorer menu".

## Shortcuts
See `docs/shortcuts-gui.md`, "Explorer menu".
