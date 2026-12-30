# Explorer context menu (roadmap 3g, stage 1)

"Удалить через Uninstaller" in the classic Explorer menu (Windows 11: under "Показать дополнительные параметры") on `.exe`, `.lnk` and folders. A click starts
`uniinstaller.exe --open-path "<path>"`. The path goes to a window of ours that is already open, or to a new one, and is mapped like a dropped file (docs/window-pick.md):
a card, an answer screen, or the forced-removal confirmation bound by `finder_force(seq)`. The path is untrusted input: it only opens a view, it never acts.
Stage 2 (`IExplorerCommand` in a signed sparse package, the top-level Windows 11 menu) is out: it waits for the owner's signing decision (docs/next-plan.md, owner decisions).

Code: `crates/core/src/open.rs` (command line, frame, peer check, server, client, verb keys), `src-tauri/src/finder.rs` (`store`, `accept`, `on_open`, `OpenPending`),
`src-tauri/src/main.rs` (`main` order, `explorer_menu`, `explorer_menu_set`), `src-tauri/nsis/hooks.nsh` (installer), `src-tauri/shell/menu.cpp` (classic handler), `ui/app.js` (settings group, `finder-open`).
Tests: `crates/core/tests/open.rs`, the unit tests of `open.rs`, `crates/core/tests/finder.rs`, `src-tauri` (`nsis_hooks_match_the_core`, the finder store test), harness self-tests
`menusb` and `findersb`. Lab: scenarios `menu-probe` (S0) and `own-menu`.

## Historical S0 result for static verbs (lab run 20261211-211626, PASS)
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

## Current registration

The S0 table is the historical static baseline. Z2-04 found that a selection beginning with a shortcut can
also receive the target's single-item verbs. The current build keeps the shortcut's own verb and uses one
classic x64 handler for executables and directories. No top-level Windows 11 command is installed.

Test visibility in an ordinary Explorer process with UAC enabled. [Windows ignores per-user COM
registration for an administrator process with UAC disabled](https://learn.microsoft.com/en-us/windows/win32/sysinfo/hkey-classes-root-key).
In a stock elevated Sandbox shell only the static shortcut verb appeared. After a guest-only reboot
with UAC enabled, the ordinary shell showed one entry for each single executable, folder and shortcut
and none for the four tested groups. A complete registration describes the stored keys. It cannot
guarantee that a given shell loads the handler. Keep UAC changes confined to a disposable guest.

All registrations are per user in the 64-bit view of `HKCU\Software\Classes`. The CLSID is
`{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}`.

- `lnkfile\shell\Uniinstaller` has caption `Удалить через Uninstaller`, `Icon` set to `"<exe>",0`,
  `MultiSelectModel` set to `Single` and `command` set to `"<exe>" --open-path "%1"`.
- `exefile` and `Directory` use `shellex\ContextMenuHandlers\Uniinstaller` with the CLSID as their default
  string. Both legacy `shell\Uniinstaller` keys are removed on migration.
- `CLSID\<id>\InprocServer32` contains the absolute, unquoted path to `UninstallerMenu.dll` beside
  `uniinstaller.exe` and `ThreadingModel` set to `Apartment`. No machine registration or self-registration.
- `src-tauri/shell/menu.cpp` implements `IShellExtInit` and `IContextMenu`. It accepts one bounded UTF-16
  path from `CF_HDROP` and ignores requests for shortcut target verbs (`CMF_VERBSONLY`), default-only
  lookups and no-verb requests. The shell thread never resolves the selected item or runs a removal.
- A click consumes one offer, rechecks both class keys, server path, apartment, marker and registration
  timestamp, and requires a non-impersonating medium-integrity user. Only a sibling ordinary executable can
  be passed to `CreateProcessW`, with an explicit application name, fixed working directory and one quoted path.
  An already open menu cannot reuse its offer after the registration changes. No command interpreter is involved.

`open::menu_state` reports `On` for the complete matching registration, `Off` when all owned entries are
absent and `Other` for a partial, unreadable, stale or mismatched registration. `open::menu_set` first calls
`ops::guard` and rejects portable mode. Enabling checks the executable, parent chain and module ACLs, pins a
regular single-link module without write/delete sharing and compares the entire file against the embedded image.
It repairs the keys and clears the marker only after verification. Disabling works even if the image is missing.
It deletes the owned keys and leaves the parent CLSID if it contains other data. The real GUI notifies the
shell of successful changes. Test keys live under `Env.menu`, with no notification to the host shell.

## The off marker and the update paths

`ExplorerMenu` is a DWORD under `HKCU\Software\github\Uniinstaller`. Zero persists across manual and automatic
updates, silent uninstall and reinstall. The [installer identity](windows-identity.md) stays the same. The
installer never writes the marker. Only the explicit app-data cleanup removes the product key. A missing
marker or nonzero DWORD permits setup. A malformed or inaccessible value prevents registration.

1. `src-tauri/build.rs` uses MSVC and the Windows SDK for the DLL and the synthetic native test. The app
   embeds the image as a verification reference. NSIS also packages a standalone copy. The portable ZIP
   contains only the GUI, CLI and empty `portable` marker.
2. NSIS copies the DLL without replacing a foreign file. It records the exact path and volume/file ID in
   the original uninstall key. A private, temporary copy of the bundled GUI runs `--check-menu-install`.
   It verifies the installed location and image without loading the module, creating a profile or opening a
   window. An unsafe or redirected location and a mismatched image leave the application without a menu.
3. Setup checks deletion rights on the owned keys before replacing the module or fully uninstalling.
   It verifies each subtree has disappeared after deletion. An access error stops the operation with
   exit code 2. A missing key is allowed.
4. Setup checks the path, attributes and recorded identity before requesting removal by handle. When
   Windows refuses to delete a mapped image, setup renames that same object to a unique temporary name
   without replacing anything. It prefers the private installer temp directory and can use the install
   directory on the original volume. The new image can take the original name while old menus are stale.
   After notifying the shell, setup retries deletion on the retained handle for up to five seconds.
   A longer hold can leave an unregistered `UninstallerMenu-<GUID>.tmp`. Setup never stops Explorer,
   scans temporary directories or schedules cleanup at logon or reboot.
5. An explicit `uninstall.exe /UPDATE` keeps the keys for the next install. Full removal unregisters the
   handler, retires the owned image and leaves unrelated replacements, neighboring keys and user choices
   alone. The tests bind the registration contract to `hooks.nsh` and the 64-bit per-user template.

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
Group "Меню Проводника": checkbox "Пункт «Удалить через Uninstaller» в меню файлов и папок", the Windows 11 note, a warning strip for `Other` with "Исправить" and "Отключить пункт меню" when changes are allowed, a danger strip for an error and an explanation when the switch is locked.
The separate disable action sends `on=false` even with a missing DLL. The repair action requires a verified module. The markup is built only from `state.info.menu` (what the core answered last) and the box is set from it again after every answer, so a refused change never
leaves it ticked. A failed action retains focus. If a successful action removes its focused button, focus returns to the checkbox. `explorer_menu_set(on)` answers the state read back. It is refused with `MENU_OTHER_USER` when the window has administrator rights from another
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
- Harness: `menusb` (group, off and on, a refusal, `Other`, repair, disabling with a missing module, focus and permissions) and `findersb` (+3: open on the list maps, open on a card toasts and forgets, open while the picker
  runs shows the busy toast); shots `popmenu`, `popmenuother`, `popmenuacct`, `popmenudebug`, `finderopensb`.
- `native_menu_selection_and_invocation` runs the MSVC synthetic tests for drop bounds, menu flags, token policy, argument handling and stale offers.
- Physical clicks, appearance and consent prompts remain [owner checks](manual-checks.md).

## Lab
- `menu-probe` (S0, above): `lab/guest/menu-probe.ps1`, analyzer rule 31.
- `own-menu`: `lab/build.ps1 -OwnSetup` (lab.ps1 passes it when the scenario is run) builds the product's own installer with `npm.cmd run tauri build -- --bundles nsis --config target\lab\tauri-lab.json`
  (`createUpdaterArtifacts: false`, so no signing key; any `TAURI_SIGNING_PRIVATE_KEY*` is removed from the process environment; the script never reads `~/.tauri`) into `target\lab\build\own-setup.exe`.
  `lab/guest/own-menu.ps1` (analyzer rule 32) runs it in the guest. The guarded `private-location.ps1` fixture
  records the original and resulting system drive ACL in that VM. (1) `/S` writes the keys. A fresh medium-integrity
  x64 STA under the same user checks the module, four single selections and nine groups. (2) Off as in the GUI, then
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
