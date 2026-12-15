# Known shortcuts: forced removal and the window finder

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of forced removal and the window
finder; the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts-scan.md on 2026-12-13 (that file was over 30 KB).

- Forced removal (`force.rs`, one comment per item in the code):
  1. No window picking ("Hunter mode"): a WebView cannot be a drag target over other windows; pick the exe instead, add a picker with a native overlay.
  2. Uninstallers are found only by `unins*` names directly in the folder; deeper folders and other names (`remove.exe`, `setup.exe /uninstall`) are missed, widen this if users report misses.
  3. A folder inside a listed program's folder is refused (`ListedHow::Inside`): plugins and mods dropped into a host cannot be forced.
  4. Unlisted Uninstall keys whose uninstaller is gone are ignored; adopt them as the target's own entry if they show up as leftovers.
  5. Services (including svchost `ServiceDll` services and drivers) refuse the pick; scheduled tasks are not checked, the scan offers them instead (never Safe).
  6. The MSI component scan reads every component key on each check, the values on up to 8 threads since roadmap 12 (514 ms with one thread, 175 ms with eight); cache it per session if it gets slow.
  7. Version info uses the first translation only; the main exe is the single exe in the folder or the one whose stem equals the folder's name.
  8. The identity check runs at begin; a program installed later around the folder is seen only by the usual scan and apply blocks.
  9. File-only identity has no neighbouring files; references are matched to the exact file only.
  10. A forced folder on another drive: every file candidate on a local NTFS drive is a no-copy row (deleted without a backup, docs/no-copy.md), on another kind of drive it is Blocked `OtherVolume`; most portable programs on the owner's machine are on `D:`.
  11. The name rule runs at begin only; the GUI hint is static and the review strip says when name search was skipped.
  12a. An exe whose sibling exes lack version info gives a file-only identity (`widen`); the user picks the folder to take it whole.
  12b. A listed program that owns the pick through none of its folder, its MSI components or a same-named shortcut is not seen.
  13. TrustedInstaller is checked on the pick and its folder only; SYSTEM-owned tool folders such as `C:\Program Files\MSBuild` pass; an unreadable owner refuses.
  14. The upward MSI rule claims a whole folder for one file (fail closed).
  15. An exe widens to its folder only with no other exe or the same ProductName; otherwise file-only, and outside the zones the file itself is then Blocked `OutsideAllowedZone`.
  16. Shortcuts are resolved by the file dialog only; core accepts an `.exe` or a folder.
  17. The clean-exit gate sees only the launcher's exit code (an NSIS uninstaller copies itself and the launcher exits 0).
  18. Lab, `force-*`: the 1-to-5 comparison of an `expect_force` scenario skips folders the inventory could not read; the real data shapes of the SCM and Windows Installer checks are proven by `force-service` and `force-msi-bare` only for one product each.
  19. `ops.rs` `force_start`: "Удалить остальное по пути" prefills only the operation's recorded install folder (a local absolute path that is a plain folder now); it never guesses from the uninstaller's or the shortcuts' folders, and a missing or linked folder falls back to the dialog with the reason (docs/force.md "Prefill from an operation"). Upgrade: more sources, each through `force::check`.
- Window finder (`finder.rs`, `src-tauri/src/finder.rs`, `src-tauri/src/picker.rs`, `app.js`, one comment per item in the code; docs/window-pick.md):
  1. Hosts, runtimes and browsers are recognised by image name only; the hosted program (a `rundll32` DLL, `javaw -jar`, a COM surrogate, a PWA id) is not read. Upgrade: `NtQueryInformationProcess(ProcessCommandLineInformation)` with `PROCESS_QUERY_LIMITED_INFORMATION`.
  2. The browsers' default AUMIDs are a short table; a missing one only drops the "web app" note. Upgrade: extend the table when a browser shows up wrong.
  3. The temp folder is a plain `Temporary` answer; the installer's own product is not looked up. Upgrade: map a running installer to the program it installs through the trace module.
  4. An advertised MSI shortcut maps by product code to a listed program only. Upgrade: read the product's own entry when it is not listed.
  5. A cancel of the picker by deactivation (Alt+Tab, a click elsewhere, a lock) leaves the main window minimized, so no focus is stolen. Upgrade: restore without activation once `SW_SHOWNOACTIVE` is shown to keep a maximized window maximized.
  6. Drag and drop does not reach a window started as administrator (UIPI blocks OLE drops from Explorer); the hint is hidden there. Upgrade: none.
  7. The highlight frame has no 1 px inner contrast line and the label uses the system GUI font at the system DPI. Upgrade: draw the line and read `SystemParametersInfoForDpi` at the monitor's DPI if either is hard to see.
  8. Taskbar buttons and tray icons answer `Windows` (the shell's window); mapping them needs UI Automation with timeouts. Upgrade: slice 6 of the plan (taskbar `Appid`, tray `NotifyIconSettings` by stem, FileDescription and ProductName).
  9. The page keeps one finder state; a second pick replaces the first. Upgrade: none needed, the core runs one pick or mapping at a time.
  10. The picker has no automated test of the live overlay (it needs a running Tauri app and an unlocked desktop); the watchdog and the panic guard are checked by reading only. Upgrade: a mock-runtime test with an injected restore callback.
  11. The minimize after `Ready` and the restore are queued to the main thread separately; a pick ended within a few milliseconds of `Ready` could restore before the minimize is handled. Upgrade: send the minimize through the same `run_on_main_thread` queue as the restore.

- Leftovers only (`ops/leftovers.rs`, docs/force.md; four comments `// shortcut:` at `uninstaller_gone`):
  1. The verdict needs the uninstaller's file absent on a mounted local NTFS volume; another disk given the same letter makes a program on the missing disk look gone when
     other programs on that letter still resolve (the dialog shows the path; everything is backed up). The drive rule catches a whole missing disk. Upgrade: the volume serial at install time.
  2. Launcher URLs, Burn, InstallShield and shared hosts are never judged gone, so their dead entries keep the dead end. Upgrade: a rule per kind with its own test.
  3. A present program folder is not removed here; the user goes to "Удалить по пути" (the result screen offers it).
  4. A dead program is removed in the window only: no batch, no CLI, no restore point. Upgrade: `uni uninstall --leftovers-only` with its own `--seen` binding.
