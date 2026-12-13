# Uninstall by window (roadmap 3b)

The user points at a window (or drops a file on the app, or picks from a list of open windows) and the program that owns it opens as a card. Nothing is
ever done to the window or its process: the finder reads, maps and opens a view. A program the list does not know goes to the existing forced-removal
confirmation, bound to the request that found it. Branch `claude/window-pick`, built on 0.5.0.

## Entry points
- Toolbar icon button `data-act="finder-pick"` (name and title "Найти программу по окну"): the overlay picker.
- "Ещё": "Найти по окну" (the same) and "Выбрать из открытых окон" (the window list, the keyboard path).
- Drop a `.exe`, a folder, a `.lnk` or a Steam `.url` file on the window (the list or an answer screen). Several paths are one `NotProgram` answer.
- Explorer menu (roadmap 3g, docs/explorer-menu.md): `uniinstaller.exe --open-path "<path>"` from the verb on a `.exe`, `.lnk` or folder. A running window gets the path over the
  hand-off pipe (it comes to the front and maps it like a drop; a busy finder only shows the busy toast); a cold start maps it at startup (`openPending` in `app_info`).
  Only the list view takes it: elsewhere a toast says so. Non-Unicode paths are refused (`BadPath`).
- Tab inside the overlay opens the window list; F5 reloads it. If the overlay cannot take the foreground (`FINDER_NO_FOCUS`) the list opens with a strip.

## Mapping (`crates/core/src/finder.rs`, read only)
`resolve(env, own, Source)` returns one typed `FinderAnswer`; the command always answers `Ok`, with the reply numbered by its request (`FinderReply { seq, answer }`).
For a process, in this order:
1. our own process or exe: `Own`;
2. package identity (the process token's family, else the window's AUMID through `shortcuts::split_aumid`): the package card (`Program` / `Package`), or `SystemPackage`
   when this user has no such package. A sparse package whose external folder holds the image gives way to the path rules;
3. no readable image: `Unreadable`;
4. the Windows folder: `Windows`; the temp folder: `Temporary` (in a sandbox the stand-in is `<sandbox root>\temp`, because the real temp folder would hold the sandbox);
5. `steamapps\common` (also a library outside the Steam folder): a listed game that holds the image gives `SteamGame`, none gives `SteamUnlisted`; it never reaches
   `force::check`, so Steam's own card (whose uninstaller removes every game) and a forced removal of Steam-managed files stay out;
6. `force::check` (rules 1 to 12, unchanged): `Listed` -> `Program` with how `Folder`, `Inside`, `Installer`, `Shortcut`; `Refused Package` -> `msix::owner_of`;
   `Refused OtherPrograms` -> `Several` (the refusal now carries `apps`, an additive field, sorted by name); other refusals stay `Refused`; `Ok` -> `Unlisted`.
Drops (`from_path`): local absolute path and not a network drive before anything is read; junctions refused; `.exe` or a folder go through step 4 to 6; a `.lnk`
maps an advertised MSI shortcut by product code first (`MsiGetShortcutTargetW`), then a package AUMID, then the target; a `.url` is read up to 64 KiB for a Steam id.
A window hosted by `ApplicationFrameHost` is mapped through its hosted process. Hosts (`rundll32`, `dllhost`, ...), runtimes (`java`, `python`, ...) and browsers are
recognised by image name and the answer carries a note "the window may belong to another program"; a browser app window (PWA) says the app is removed in the browser.
Weaker evidence (`Inside`, `Installer`, `Shortcut`) shows a warning strip on the card instead of a statement.

## Reads (Win32, all in `finder.rs`)
- Process: `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`; when it is denied, the handle-less `NtQuerySystemInformation(SystemProcessIdInformation)` path
  (`nt_to_dos` turns the NT path into a drive path, network paths are `None`); the last fallback is a Toolhelp name. No modules, no command line, no memory.
- Windows: `EnumWindows` in z-order under a per-monitor-v2 DPI guard (physical bounds), DWM extended frame bounds and the cloaked flag, `top_at` and `listable` as pure
  filters, the AUMID through `SHGetPropertyStoreForWindow`. Our own windows are skipped before their title is read. Titles lose control characters; bidi and
  invisible characters stay and are made visible by the page (`vis()`, `visRaw()`) and by the overlay label (`mark_invisible`).

## The overlay picker (`src-tauri/src/picker.rs`)
- One dedicated thread owns three windows: a transparent topmost overlay (alpha 1, cross cursor) over the virtual screen, a click-through highlight frame (a region
  of outer minus inner) and a click-through label ("file - title"). The label is kept inside the work area of the cursor's monitor.
- Input comes from screen coordinates (`GetCursorPos`), never from `lParam`. Button up (the capture is released after the pick is recorded) and Enter pick; Esc and a
  right click cancel; Tab ends with the list. A loss of the foreground, `WM_CANCELMODE`, a display change, a session lock (`WTSRegisterSessionNotification`) and
  120 s without input cancel.
- Focus protocol: the overlay requests the foreground and checks it. If it does not hold it, nothing else happens and the command answers `FINDER_NO_FOCUS`.
  Only after `Ready` the main window is minimized with `SW_SHOWMINNOACTIVE`; the overlay checks the foreground again 300 ms later. On a pick, Esc, a right click, Tab or idle
  while the overlay still holds the foreground, the main window is restored and activated on its own thread (`run_on_main_thread`; the overlay thread keeps delivering sent
  messages meanwhile). After a cancel by deactivation nothing is activated and the main window stays minimized.
- Safety: a guard destroys the windows and clears the busy mark on any exit of the thread (a panic included). A watchdog thread sends `WM_NULL` with a timeout every
  500 ms; if the loop stops answering, or after 130 s, it makes the windows click-through and hides them. No input is ever sent to any window (no `SendInput`, no
  tao `set_focus`), no message is posted to another process, and nothing is elevated.

## State and binding (`src-tauri/src/finder.rs`)
- `FinderSlot { seq, target, list, dropped, unlisted }` and `FinderBusy`. One picker or mapping runs at a time (`FINDER_BUSY`). Every mapping takes the next `seq`
  under the lock; an answer, a bound path or a window row belongs to its request only.
- The page never holds a path or a window handle. `finder_windows` returns rows without handles, `finder_window(index)` binds a row (`IsWindow` and the same pid, else
  `FINDER_GONE`), `finder_resolve` re-reads the window's pid before mapping (changed or closed: `Gone`).
- `Unlisted` is the only way to a forced removal: `finder_force(seq)` requires `seq` to be the current request with an `Unlisted` answer, runs `force::check` again on
  exactly that path, and only then writes `ForceSlot`. Otherwise `FINDER_STALE` and `ForceSlot` is untouched. The confirmation shows what `ForceSlot` holds now, with the
  strips "Программы нет в списке установленных" and, for a window, "Программа сейчас запущена", and a bar button "Выбрать другой путь".
- The page drops a reply whose `seq` is not newer than the last one it applied (`finderSeen`).
- Drop: `Builder::on_webview_event` stores the paths (replacing older ones) and emits `finder-drop`; while the finder is busy it stores nothing and emits
  `finder-drop-busy`. The page asks for the answer (`finder_dropped`) only on the programs list or an answer screen; elsewhere it calls `finder_forget` and shows a toast.

## Tests
- Unit: `classify`, `nt_to_dos`, `split_aumid`, `url_steam_id`, `steam_common`, `host_of`, `mark_invisible`, `top_at`, `listable`, the finder state (bind, stale seq, newer
  request, no unlisted answer, busy) and the picker's pure helpers (`thickness`, `place_label`, `label_text`, `PickEnd` JSON).
- Live and harmless: `process_of_self`, `nt_image_of_self`, a hidden window of our own thread is not read, a DPI-unaware test process still gets physical bounds.
- Sandbox: `crates/core/tests/finder.rs` (folder, inside, link, unlisted with nothing written, several, Steam in and outside a library, `.url`, package by path and by
  window, a sparse package, a process through its image, Windows, temp, outside the sandbox, bad path, not a program, gone, own, many). `snapshot` equal before and after.
- `real_system_finder` (ignored): counts of answer kinds and times, no names. Measured 2026-12-09: 25 visible windows listed in 0 ms; mapping 0 to 300 ms, an unlisted
  program 2.4 to 2.8 s (`force::check` reads the registry and shortcut places).
- UI: the `findersb` self-test (31 checks) and the shots `finderwaitsb`, `findermapsb`, `findercardsb`, `findercardwebsb`, `findersteamsb`, `finderunreadsb`,
  `finderseveralsb`, `finderwindowssb`, `finderlistsb`, `finderdropsb`, `finderdroprsb`, `finderunlistedsb` (docs/ui.md).
- The overlay itself is not unit-tested: it needs a running Tauri app and an unlocked desktop. The owner's checks are in docs/manual-checks.md.

## Not done (known gaps, docs/shortcuts-force.md "Window finder")
Taskbar buttons and tray icons (slice 6, UIA): they answer `Windows` (the shell's own window). A lab scenario. Icons in the window list. Reading command lines of host
processes. A global hotkey. Any action on the picked process.
