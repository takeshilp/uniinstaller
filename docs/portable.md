# Portable mode (roadmap 3p)

A portable copy runs from any folder (a Desktop folder, a stick, `D:\Tools`) and installs nothing. This file is the contract, the data table, the threat model and
the tests. Code: `crates/core/src/portable.rs` (marker, start plan, location rule, window place), `helper::start_mode` and `helper::launch`, `src-tauri/src/main.rs`
(`start_plan`, the window build, `update_guard`, `apply_place`), `watchdog.rs` (the native boxes), `open::menu_set`.

## The marker contract (public)
A plain file named exactly `portable` (any content, no extension) in the same folder as `uniinstaller.exe` means:
1. The GUI keeps its own UI state beside the exe in `portable-data\`: the WebView2 profile (`portable-data\webview`, which holds the theme, glass, sort and the restore-point
   choice) and the window place (`portable-data\window.json`).
   A window that already has administrator rights uses `portable-data\webview\elevated`. Its web preferences are separate.
   Granting the helper rights keeps the normal profile. The helper has no WebView.
2. It writes nothing to install the program: no Explorer menu keys (the switch is disabled, and the core refuses both ways), no open-pipe server and no hand-off, no updates
   (`update_check` and `update_install` return `Err("portable")`, no automatic check at start; the updater plugin stays registered).
3. Removals, backups, history and journals stay **on this computer and account**: the user store `%LOCALAPPDATA%\uniinstaller-data`, and the protected store
   `<ProgramData>\uniinstaller\<SID>` for work with rights. They are shared with an installed copy of the same account.
4. Rights through "Выдать права администратора" are granted only when no other account can change the exe, its folders or `portable-data` (the location rule below).

This **changes the roadmap sketch** ("keeps its data folder beside the exe", docs/next-plan.md 3p): only the window state travels with the copy. Owner decisions of 2026-12-12:
operations stay on the machine (Q1) and the location rule applies to the portable copy only (Q2). Other questions took their defaults (the list is at the end).

## Where every piece of data lives
| Data | Portable copy | Why |
|---|---|---|
| Operations with quarantine and registry backups, plans, reports, traces, batches, startup journal, upgrades, `settings.json`, locks, the restore-point pending record | `%LOCALAPPDATA%\uniinstaller-data`, unchanged | D1 below |
| Protected store, helper, plan binding | `<ProgramData>\uniinstaller\<SID>`, unchanged | the rules do not change |
| Signature cache | in memory, unchanged | |
| Signature AppContainer profile | a Windows profile by name (docs/signatures.md); left behind | it cannot live in a folder |
| Explorer menu verbs and the off marker | never written: the switch is disabled and `open::menu_set` returns `MENU_PORTABLE` both ways | a verb pointing at a stick dangles; "off" from a portable copy would delete the keys of the installed copy |
| `--open-path` pipe | no server and no hand-off (the copy still maps its own `--open-path` value) | no menu sends clicks to it |
| Updater | `update_check`, `update_install` refuse; no automatic check | updating would install a second, non-portable copy |
| WebView2 profile | `<exe dir>\portable-data\webview` (the window is built in `setup` with `data_directory`; the config's `dataDirectory` takes relative paths only) | UI state travels with the copy |
| Window place | `portable-data\window.json`; `tauri_plugin_window_state` is not registered (it creates `%APPDATA%\<identifier>` even for an absolute name) | |

What a portable copy leaves on a machine: the user store (once something is removed or the backup settings change), the protected store (once something is removed with rights),
the signature AppContainer profile, and Windows' own traces of any exe that runs (Prefetch, MuiCache, UserAssist).

### D1: why operations stay on the machine
1. **Quarantine volume.** The portable executable has the same machine-local journals as an installed copy.
   [Secondary quarantine](volume-quarantine.md) binds additional payloads to their fixed NTFS volume, owner and
   original store. Carrying the executable elsewhere transfers no backups. Existing operations retain [D2](no-copy.md).
2. **Machine binding.** Manifests name this machine's paths, keys, services and rules; a restore on another machine would write them there.
3. **Tampering.** A portable folder can be writable by others (`D:\` gives Authenticated Users `0x1301bf`, measured; FAT and exFAT have no ACLs). A forged manifest or `.reg` backup would steer the user's own restore.
4. **Unplugging.** Pulling a stick during an apply would leave files half-moved.

## Start rules (GUI `main()`, after the `--sig-worker`, `--remove-sig-container` and `--helper` branches)
- `portable::detect(exe)`: the canonical exe folder holds a plain file `portable` (`paths::look == Look::File`; a folder of that name and `portable.txt` do not count). It answers `<exe dir>\portable-data`. `Look::Unknown` counts as not portable (with a lab-log line).
- The marker is independent of `UNIINSTALLER_SANDBOX`: stores follow the sandbox as always.
- `portable::plan(detected, probe)` is the pure decision (`StartPlan`: refusal, data folder, build in `setup`, window-state plugin, open server, updates); `main()` follows it. `portable::probe` finds a network volume or a folder that cannot be written (create `portable-data`, then create and delete `.probe` in it).
- A refusal shows a native box (`watchdog::message_box`, strings from `nativeStartup` in `ui/strings.js`) and exits with code 4 (`watchdog::PORTABLE_EXIT`). Code 4 also exists for `--sig-worker` and the helper's `STORE`; these are different process modes and are never read together.
  - Network: "Переносная версия не запускается из сетевой папки. Скопируйте папку программы на этот компьютер."
  - Not writable: "Переносная версия не может писать в свою папку {path}. Скопируйте папку туда, где есть права на запись."
  - Missing runtime. A single Russian dialog advises installing or repairing Microsoft Edge WebView2 Runtime. Other window creation errors include the underlying error text.
  - With `UNIINSTALLER_LAB` set each refusal also writes a `lab_log` line (`portable refused: network`, `readonly`, `window ...`).
- The 30 second watchdog covers the runtime check and the portable window build. The window signals readiness only after a successful build. See [startup](explorer-menu.md#the-hang-and-the-startup-watchdog-src-taurisrcwatchdogrs).
- A marker placed in the installed folder makes that copy portable, and the NSIS uninstall then leaves `portable-data` (shortcut 7).

## The location rule (threat model)
- **No check in the exe can undo a replaced exe.** Whoever can write the exe owns every run of it.
- **What the rule closes, stated narrowly:** the window from the genuine GUI's start to its `runas` of its own path (another account that can rename or replace the exe or a folder above it can swap the file; renaming a running image is allowed on NTFS; the swapped file gets the nonce on its command line and full rights, and this machine elevates without a prompt), and it stops the genuine copy from being used for grants in a place others can change.
- **What it does not close:** tampering before the start, and "Run as administrator" (shortcut 5). No text recommends it.
- The WebView2 profile is code-equivalent (service workers and cache storage can serve script to a page that calls every command), so `portable-data` is judged like the exe folder.
- The helper reads nothing from the portable folder except its own image (it reads only the protected store). This invariant is also in docs/elevation.md.

**The rule:** in `helper::launch`, Elevate mode only, when `portable::rule_applies(exe)` holds, `portable::location(exe)` must be `Private`; otherwise `launch` returns `Unavailable{why:"location"}` before any `runas`. There is no check in `run_main` or in `store::open_system` (the elevated process is already whatever the file was; a check there would break `uni-lab helper-serve`). `launch` runs `runas` on the **canonical** exe path, so a junction in the spelled path cannot be retargeted between the check and the launch (this applies to every copy and changes nothing for the installed one). The sandbox's unelevated child is never gated. `rule_applies` is the one switch: widening the rule to every copy later is that one line (Q2).

`location(exe)`:
1. Canonicalize the exe. Not `X:\...`, or `GetDriveTypeW` of `GetVolumePathNameW(exe)` is `DRIVE_REMOTE`: `Network`.
2. The volume lacks `FILE_PERSISTENT_ACLS` (FAT, exFAT, CDFS, UDF): `NoAcl`.
3. Otherwise judge with `store::sd_report`, in order: the exe file, `portable-data` (if it exists), the exe folder, then every path component down to the drive root `X:\` (the ancestors of a mount point are judged too).
   - The owner must be SYSTEM, Administrators, TrustedInstaller or the token user.
   - Inherit-only ACEs and deny ACEs are ignored; any other ACE type (and a null DACL) is refused.
   - An allow ACE of a SID outside {SYSTEM, Administrators, TrustedInstaller, OWNER RIGHTS, the token user} must not hold the role's mask. Ancestor: `PARENT_DANGER` (DELETE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER, GENERIC_ALL). Exe folder and `portable-data`: that plus FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY and GENERIC_WRITE (DLL planting). File: WRITE_DATA, APPEND, DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL, GENERIC_WRITE.
   - Groups the user belongs to (Users, Authenticated Users, Everyone) and foreign SIDs count as others. A read error is `Unknown{path}` (refused).
4. `Private` means only trusted principals can change the chain at the time of the check; `launch` recomputes it on every grant.

Measured with `Get-Acl` on the owner's machine (2026-12-12): `C:\` is owned by TrustedInstaller, Authenticated Users hold `LC` (0x4) on the root itself (fine for an ancestor) and Modify inherit-only; `C:\Users` is owned by SYSTEM; `C:\Users\<me>` by Administrators; `AppData`, `Local`, `Uniinstaller` and the exe are owned by the user and other accounts have read-and-execute or list-only, so the installed path is `Private` (`real_system_location`); `D:\` and `D:\5Claude` give Authenticated Users `0x1301bf`, so they are `Shared`. `%TEMP%` of that profile is `Shared` too (two other accounts hold `0x1301bf` there), so the tests use a scratch folder in `%LOCALAPPDATA%`. A copy in the profile can be granted rights; one in `C:\Tools`, on `D:` or on most sticks cannot.

UI texts (`ui/strings.js`, `helperLocation`): Shared "Папку программы могут изменить другие учётные записи ({path}). Скопируйте папку в свой профиль, например на Рабочий стол."; NoAcl "Диск без прав доступа (FAT/exFAT): права администратора недоступны."; Network "Сетевая папка: права администратора недоступны."; Unknown "Не удалось проверить права на {path}." The advice is "copy", never "move": a moved folder keeps the ACEs it inherited at its old place (test `moved_folder_keeps_its_aces`). The CLI's `--elevate` prints one English line (`flow::LOCATION_TEXT`).

## The release zip
`Uninstaller_<v>_x64_portable.zip` holds exactly `uniinstaller.exe`, `uni.exe` and an empty `portable`. `.github/workflows/release.yml` builds it after the signed installer, fails unless the entries are exactly those three and `portable` is empty, attaches it with `gh release upload`, and appends its SHA-256 to the release text. The release is public (`releaseDraft: false`) before the zip is attached, so for a short time the page has no zip. The zip is not signed; the hash is in the release text. It carries no WebView2 installer: a machine without the runtime shows the missing-runtime box. A downloaded zip carries `Zone.Identifier`: open the file's properties, tick "Разблокировать", then unpack (otherwise each grant may show the "Open File - Security Warning"; `SEE_MASK_NOZONECHECKS` is deliberately not used).

## Window place
`portable-data\window.json` is `{x, y, w, h, maximized}` in physical pixels, written on `CloseRequested` through a temp file and a rename (a maximized window keeps the last normal place and sets the flag). It is read before the window shows (the window is built hidden and shown after the place is applied); the corner is used only if it lies on a monitor that exists now, otherwise the window is centered. Fit the normal rectangle to the work area before applying the maximized flag. A missing, garbled, oversized or implausible file means the defaults (`parse_place`).

## Tests
- Core, `portable.rs`: `judge_table` (the measured SDDL strings as fixtures, foreign owner, AU 0x4 on an ancestor allowed and on the exe folder refused, write on the file, inherit-only and deny ignored, ACE type 5 refused, AppContainer RX allowed, the user's full control allowed, a Shared `portable-data` under a Private folder, a Shared component above a Private mount-point folder); `detect_table`; `plan_table`; `probe_writes_and_cleans_up`; `location_real_temp` (a real folder is `Private`, then `Shared` after `icacls /grant *S-1-5-32-545:(CI)M`); `moved_folder_keeps_its_aces`; `window_place_is_read_leniently`; `location_json`. The two real-ACL tests use a scratch folder under `%LOCALAPPDATA%` and say "skipped" when that chain is not `Private` (a CI runner may differ). `real_system_location` (ignored, read-only) prints the installed exe's place.
- `helper.rs`: `start_mode_table` (location by mode, the sandbox never gated), `location_of_follows_the_marker`, the JSON of `Unavailable{why:"location"}`. In a debug build `launch` answers `debug` before any location, so the wiring through `launch` is proven only by the lab.
- `tests/open.rs`: `a_portable_copy_never_touches_the_menu`. `src-tauri`: `config_has_one_main_window_first` (the `windows[0]` assumption), `a_portable_copy_never_updates`, `menu_why_names_a_portable_copy`, the watchdog string test. CLI: `the_location_reason_has_its_own_text`.
- UI harness: self-test `portablesb` (6 checks: no update call at start, the Settings line, no update button, the disabled menu box with its reason, the rights row with the Shared text and no grant button, no "Запуск от имени администратора" advice) and the shots `popportable` (Shared), `popportablenoacl`, `popportablenet`, `popportableok` (Private: the grant button stays). The mock is `PORTABLE-MOCK`/`PORTABLE-SHOTS` in `tools/ui-harness/mock.js`.
- Lab scenario `portable` (analyzer rule 45, docs/lab-scenarios-security.md): row 0 `uni-lab location` says `shared` for a shared folder and `private` for the profile; row 1 `uni uninstall --elevate` from a shared folder is refused with the location text and starts no helper; 1b the same from a private folder is not stopped by the rule; row 2 the GUI from a private folder creates `portable-data`; row 2b requires a visible window, a request from the page, the WebView2 profile under `portable-data` and no app-specific AppData folders. In row 3 the GUI from a read-only folder logs `portable refused: readonly` and creates nothing.

## What stays unproven by agents
The lab verifies startup and the profile paths under a medium token inside Windows Sandbox. The owner checks the downloaded zip
and installed copy in a normal desktop session (docs/manual-checks.md, “Portable copy” M1–M5). Those checks cover actual grants of rights,
Settings and update controls, the Explorer switch, zone warnings, FAT32/exFAT, a network share, a machine with no runtime and the saved window position.

## Shortcuts (each is also a `// shortcut:` comment in `portable.rs`, `main.rs` or `release.yml`)
1. Only the exact name `portable` is a marker; upgrade if users trip over `portable.txt`.
2. Network and read-only folders refuse to start (no temporary profile); upgrade if asked.
3. Operations stay on the machine; upgrade with the per-volume quarantine (roadmap 3f-7) if the owner wants them on the stick.
4. Every SID outside {me, SYSTEM, Administrators, TrustedInstaller, OWNER RIGHTS} is a writer, foreign SIDs on NTFS sticks included; upgrade by resolving local accounts if technicians need grants from NTFS sticks.
5. "Run as administrator" on a portable copy is not gated (and not advised); upgrade together with a per-machine signed install.
6. The location rule applies to portable copies only (`rule_applies`); upgrade to every copy after the owner's decision (Q2), with a release-notes line for installs outside the profile.
7. A marker in the installed folder makes it portable, and the NSIS uninstall leaves `portable-data`.
8. The signature AppContainer profile is left behind (docs/signatures.md).
9. Profiles carrying a "Domain Admins" full-control ACE read as Shared; upgrade by trusting domain admin groups if a managed machine needs grants.
10. A volume mounted in a folder is judged through its outer path components down to `X:\`; the mount point's own volume root ACL is the component's.
11. The zip is attached after the release is public, without a signature; the SHA-256 is in the release text.

## Owner questions and the answers taken
Q1 operations beside the exe: no, they stay on the machine (confirmed 2026-12-12). Q2 the rule for every copy: no, portable only (confirmed). Q3 grants from Shared, FAT/exFAT or network folders after a confirmation: no. Q4 remember the window in portable mode: yes (`window.json`). Q5 a "make portable copy" action: no, the zip plus these docs. Q6 accept `portable.txt`: no. Q7 network and read-only: refuse to start.
