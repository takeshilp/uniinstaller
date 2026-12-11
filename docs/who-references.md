# Who references this file (report only)

## What it is and is not
The user pastes a path (for example from an antivirus report) and gets a report of what in the system points at that file or folder: running
programs, autostart places, services, scheduled tasks, WMI subscriptions, IFEO, Winlogon, AppInit, App Paths, firewall rules, handlers, COM
servers, event sources and compatibility records. It is **not** a virus check and not a cleaner: nothing is removed, killed, quarantined or
changed, and "nothing found" never means "clean". Code: `crates/core/src/who.rs` (`who::find`), records in `model.rs` (`WhoReport`), CLI
`uni refs <path>` (prints the JSON), GUI view "Кто ссылается на файл" (see "GUI"). Stage 5's `references::find_no_disk` is reused for the
firewall, handler, COM and event-source places (docs/references.md).

Not in this stage: the file's digital signature (stage 5c, below).

## Input and path resolution
`who::clean_input` takes a **pasted path only** (no file dialog: it resolves shortcuts itself and loads shell extensions into our process). After
trimming spaces and one pair of quotes: `/` becomes `\`, a leading `\\?\` or `\??\` is dropped, the rest must be `X:\...`. Refused with a fixed
text (the UI maps the text): empty, longer than 4,096 characters, control characters, UNC, device and NT paths (`\\.\`, `\Device\...`,
`GLOBALROOT`), relative and drive-relative paths, wildcards and `"<>|`, a `:` after the drive (streams), `.` and `..` components, a drive root.
Case, trailing dots or spaces inside names and device-like names (`aux.exe`, `nul.txt`) are **accepted**: every disk call of `who.rs` uses the
literal `\\?\` form, so Win32 does not rewrite them (measured in `walk_long_short_links_and_denied`: `a.` and `nul.txt` are found through
`FindFirstFileExW` and hashed).

**Drive check (no I/O).** `QueryDosDeviceW("X:")` decides: `\Device\Harddisk*` and `\Device\CdRom*` are local, `\??\UNC\...`, LanmanRedirector,
`\Mup`, WebDav, RdpDr or a `;` is a network drive (refused: `who: network drive`), `\??\X:\...` is a SUBST drive (followed as text, at most 4
hops, the drive is checked again), anything else or no such drive is "not a disk": no disk access at all, everything is searched as typed
(note `noDisk`).

**The walk** (`walk`) goes component by component with `FindFirstFileExW` (long and 8.3 names, attributes, reparse tag) and **never goes through
a link**: a name-surrogate reparse point (junction, mount point, symbolic link) on the way stops it (note `throughLink`) and the rest of the path
is searched as typed; so does a component with a recall attribute (a cloud placeholder that would fetch, note `cloud`). Why: a junction can name an
object-manager path such as `\RPC Control\x` that leads anywhere (docs/research.md section 2). Non-surrogate reparse folders without a recall
attribute (a populated OneDrive folder) are walked through (from the documentation, not verified). A link as the last component gives `isLink`.
No path of the target is ever resolved with `paths::canonical`, `fs::canonicalize` or another link-following call.
A name that does not exist gives `notOnDisk`: the path is still searched as written ("what is left after the uninstall"). A missing path without a
trailing `\` is a file. Access denied on the **last** component while every earlier one was a plain folder (a parent the user may not list, such as
`C:\Windows\Temp`) opens the name itself (`READ_ATTRIBUTES`, `OPEN_REPARSE_POINT`) for its attributes; otherwise the note is `denied`.

**Spellings searched** in 5b's own places: the long path, the path as typed on a SUBST drive (if different), the all-8.3 spelling (if different),
the bare file name when the file lies directly in `System32`, `SysWOW64` or the Windows folder (`shell32.dll` in a value). Stage 5's places get the
long spellings only; for a file in those folders they are listed as "searched by the full path only" (`fullPathOnly`).

## Places
All keys are opened with `KEY_READ`; a missing key is empty, any other failure is listed as **not checked**, never as "nothing found".

| Source (`WhoSource`) | What is read | Text matched | Not checked when |
|---|---|---|---|
| `process` | Restart Manager (`rm::holders`) for an existing plain file with an ordinary name (no trailing dot or space, no device-like stem): processes that run, load or hold it, services included. Otherwise Toolhelp plus `QueryFullProcessImageNameW` against every spelling (a folder: image inside it) | the image | the RM reports bit 1 (some processes could not be inspected); image paths the process list could not read (counted) |
| `run` | `env.autoruns`: Run, RunOnce and the policy Run key in HKCU, HKLM 64 and 32 | every REG_SZ/EXPAND_SZ value | key denied |
| `startup` | user and common Startup folders: `.lnk` through `shortcuts::link_command` (program and arguments, never `Resolve()`), `SCRIPT_EXT` files (first 64 KiB, UTF-8 or UTF-16LE); the target itself inside a Startup folder is a hit (`inside`) | the command, the script text | a folder that is a link, on a network or in the cloud |
| `service` | `ImagePath`, `FailureCommand`, `Parameters\ServiceDll` of every service key; `disabled` when `Start` = 4 | the text, `\SystemRoot\` and `\??\` forms normalised (`sysobj::image_text`) | a `Parameters` key that cannot be opened (4 on the owner's machine without rights) |
| `task` | `sysobj::tasks_counted`: each exec action, plus the action joined to its working folder when it is relative; `disabled` = task off | the action | tasks the scheduler skipped (counted); **without administrator rights always one `rights` entry**: Windows hides part of the tasks |
| `wmi` | event consumers of `ROOT\subscription`, `ROOT\default`, `ROOT\cimv2` (local WMI, 5 s per answer): `CommandLineTemplate`, `ExecutablePath`, `ScriptFileName`, `ScriptText` | each property | a namespace that does not answer or fails |
| `ifeo` | `Image File Execution Options` (both views) and `SilentProcessExit`: `Debugger`, `VerifierDlls`, `MonitorProcess` and the same under each filter key (`FilterFullPath`, `Debugger`); for a file target a key named like the file with such a value is a `byName` hit | the value | an exe key that cannot be opened (2 on the owner's machine) |
| `winlogon` | `Shell`, `Userinit`, `Taskman`, `AppSetup`, `GinaDLL`, `VmApplet`, `Notify\*\DLLName` (HKLM both views, HKCU) | the value | key denied |
| `appInit` | `AppInit_DLLs`; `disabled` unless `LoadAppInit_DLLs` = 1 | the value | key denied |
| `appPaths` | default value and `Path` of every App Paths key | the value | key denied |
| `firewall`, `handler`, `com`, `eventSource` | stage 5 (`references::find_no_disk`, docs/references.md) | as there | as there |
| `appCompat` | the value **names** of `AppCompatFlags\Layers` and `Compatibility Assistant\Store` | the name | key denied |
| `package` | `msix::owner_of`: the package whose installed folder or data folder holds the target, read only when the target lies under `WindowsApps` or `%LOCALAPPDATA%\Packages` (the list costs about 180 ms). `place` is the family name, `name` the display name, `text` the full name | the path | package read failed |

A hit holds: `place` (key display plus ` → <value>` where the value name matters, a file path, a task path, a namespace, `PID <n>`), `name` (what a
person recognises), `text` (environment expanded, control characters dropped, at most 1,000 characters), and the flags `decoded`, `byName`,
`disabled`, `inside`. Output is sorted by (source, place, name); the same entry seen through both registry views is shown once; at most 300
hits per source are kept, the rest is counted in `dropped`.

## Matching
`who::names(hay, needles, folder)` is **lexical substring matching with boundaries**, not command-line parsing, so the target is found as the
program or inside arguments: quoted or not, with `/`, doubled `\`, `\??\` / `\\?\` prefixes, `%VAR%` (expanded first), `rundll32 x.dll,Entry`,
`cmd /c`, `powershell -File/-Command`. The text and the needle go through `references::squash` (lowercase, `/` as `\`, runs of `\` collapsed). A
boundary is a **deny list** (a following letter, digit, `.`, `-`, `_`, `~` or non-ASCII character means another name): missing a reference is worse
than a rare false match. Before a path needle: anything but an ASCII letter or digit. After a file target: anything that is not such a character
and not `\`. After a folder target: `\`, or anything that is neither such a character nor white space (so `C:\Program` never matches
`C:\Program Files`). A bare file name additionally needs a non-`\` character before it.

**Base64, one level.** Each maximal run of `[A-Za-z0-9+/=]` of at least 12 characters is decoded (standard alphabet, `=` only at the end, length a
multiple of 4) and searched as UTF-16LE and as UTF-8: PowerShell `-EncodedCommand` and its abbreviations, and plain Base64. A hit from a decoded
text has `decoded` set and shows the decoded text (`РАСШИФРОВАНО ИЗ BASE64` in the GUI). A text over 64 KiB is not searched (`tooLong`).

**What is not detectable** (the report says so in the GUI): paths built at run time or by concatenation, `^` or backtick escapes, compressed data,
URL-encoding, nested Base64, other encodings, relative paths (except task working folders), copies under other names or in other folders, hard
links, paths that go through junctions, mixed 8.3 spellings, other users' autoruns, code injected into other programs, drivers and rootkits,
browser extensions, the hosts file and proxy settings.

## File facts
Size, created, modified and the hidden/system attributes come from the walk. **SHA-256** is streamed with BCrypt (cap 4 GiB) and read **last**,
after every place: reading may make the antivirus scan and quarantine the file, so the report is complete by then (the UI says so). The file is
opened with share `READ | DELETE`, `SEQUENTIAL_SCAN | OPEN_NO_RECALL`, no `OPEN_REPARSE_POINT` (WOF and dedup files would read as their raw
stream), and the handle's final path must equal the walked path or the hash ends `changed` (a folder swapped for a link after the walk). No hash
for: a folder, a missing file, a link, a cloud placeholder, a path that is not a local disk, access denied, a file open for writing (`inUse`),
the antivirus (error 225/226), more than 4 GiB, an error (`HashSkip`, with Windows' text for `error`). Nothing is loaded, executed, parsed,
verified or extracted: no `LoadLibrary`, no `SHGetFileInfo`, no icon or version resource, no signature check.

## Threat model
- **The input file may be malicious.** Our code reads its bytes into BCrypt for the hash (no parsing) and nothing else. The hash read comes last
  and may make the antivirus scan and quarantine the file. Windows' own code may go further inside calls we make: the Restart Manager names each
  holder by reading its exe's version resource (so a running malicious exe's resource is parsed in our process; not verified), keeps session keys
  under `HKCU\Software\Microsoft\RestartManager` and may log Application events 10000/10001 (not verified). The docs and the UI therefore say
  "Uniinstaller changes nothing", not "nothing changes". The locked-files flow already uses the Restart Manager the same way.
- **Links and the network.** UNC, device and NT paths are refused; a network drive is recognised from the device name without I/O; the walk
  stops at every junction, mount point and symbolic link and at recall placeholders; stage 5 places never touch the disk (`find_no_disk`);
  Startup folders are read only when local and link-free; WMI, the Task Scheduler and the Restart Manager are local services. Residual: a folder
  swapped for a junction **after** the walk is followed by Windows when the file is opened for the hash or by the Restart Manager (the hash then
  ends `changed`, after the fact). Only a program already running as this user can win that race, and it gains nothing that user lacks.
  Nothing is uploaded or looked up; that no packet leaves is **not measured**.
- **Untrusted text** (registry, tasks, WMI, `.lnk`, Startup scripts, process names): text only, never run or resolved; caps (64 KiB per text,
  1,000 Startup entries, 300 hits per source, 1,000 WMI consumers, 5 s WMI wait); control characters dropped in the core; in the window every
  string is escaped and bidi or invisible characters are shown as `⟨U+XXXX⟩`.
- **Rights.** Unelevated by default and never through the helper (the protocol is unchanged); `KEY_READ` only; the Restart Manager and `OpenProcess`
  with query rights only. Other users' hives are never loaded.
- **Changes nothing of its own.** No write except the export file the user asks for, in the user store (`ops::export_who`, below).
- **Enforced by tests.** `who.rs` hands every path it gives to the file system through `look()`. `every_disk_call_goes_through_look` scans the
  source: any line with `fs::`, `.open(`, `symlink_metadata(`, `.exists(`, `.is_file(`, `.is_dir(`, `canonical`, `read_dir`, `FindFirstFileExW`,
  `rm::holders` or `link_command` must also hold `look(` (keep such calls on one line; the registry helpers are named `reg_open` / `reg_sub` so
  they are not mistaken for file opens). `only_the_target_and_startup_are_looked_at` records the calls of `find` for three targets: every path
  is the target, one of its ancestors, a Startup folder, one of its ancestors or an entry directly in it. `walk_long_short_links_and_denied`
  checks that nothing below a junction is looked at.

## GUI
The program list has a toolbar button "Кто ссылается на файл" (before "Удалить по пути"). The view (`views.who` in `ui/app.js`) shows: the back link, the
title with the badge "ТОЛЬКО ОТЧЁТ", a warning strip that is always there ("not a virus check, no references does not mean clean, Uniinstaller changes
nothing, the hash and the report are sent nowhere"), a card with one text field (a **pasted** path, up to 4,096 characters) and "Найти ссылки", and
below it either the spinner, a danger strip with the Russian text of a refused input (`S.errors`, keyed by the core's exact text), or the result:
1. "О файле" / "О папке": the path, the other spellings searched, size, created and modified, hidden/system, the SHA-256 in a read-only field with
   "Копировать" (the clipboard, else the field is selected and a toast says "нажмите Ctrl+C"), why there is no hash otherwise, one info strip per note,
   the report time. No signature row (stage 5c).
2. The summary ("Найдено N ссылок в K местах" or "В проверенных местах ссылок нет. Это не значит, что компьютер чист.").
3. One card per source with hits, in the order of `WhoSource`: title, count, description, and per hit its name, place and text with the pills
   "ПО ИМЕНИ", "РАСШИФРОВАНО ИЗ BASE64", "ОТКЛЮЧЕНО". **No checkbox, no folder button, no action of any kind.**
4. "Проверено, ничего не найдено": the sources with no hit and no unchecked entry. "Проверено не всё": every unchecked entry (the tasks line without
   rights, processes that could not be inspected, denied keys), then the dropped counts. "Что этот отчёт не видит": the fixed list of what is not covered.
The bottom bar has "Сохранить отчёт (JSON)" (`who_export`, a toast with the path of `data_dir\reports\who-<ms>.json`) and "Проверить снова".
Leaving the view and coming back keeps the path and the report. Enter in the field starts the search. UI Automation may set the field without an
input event, so `who-find` reads the field's value.

**Every string of a report goes through `vis()`**: bidi and invisible characters (U+061C, U+200B-200F, U+202A-202E, U+2066-2069, U+FEFF) become visible
labels `⟨U+XXXX⟩`, then HTML is escaped. **There is no file dialog**: it resolves shortcuts itself and shows icons, and the folder may be the suspicious
one. Commands: `who_find(path)` runs `who::find` in this process (never through the helper) and keeps the report in `WhoSlot` for the export only;
`who_export()` writes it (`Err("search first")` when empty).

**Manual walk** (sandbox only, the title bar shows the ПЕСОЧНИЦА pill; never open this view on the real system, the counts come from
`real_system_who`): `uni sandbox-clean`, `uni sandbox-seed` (seeds `seed_who` too), `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set.
1. The program list: the new toolbar button. The empty view: strip, field with the placeholder, button, paste note.
2. `<sbx>\suspect\agent.exe` through the field and "Найти ссылки": 13 Б, the hash `057bd61b...3b893`, "Найдено 15 ссылок в 10 местах": Run 2, Startup 2,
   Services 1 (ОТКЛЮЧЕНО), Tasks 1 (РАСШИФРОВАНО ИЗ BASE64, the decoded command is shown), WMI 1, IFEO 3 (one ПО ИМЕНИ), Winlogon 1, App Paths 1, Firewall 1,
   Compatibility 2; "Проверено, ничего": processes, AppInit, handlers, COM, event sources; "Проверено не всё": the tasks rights line; the not-covered card.
3. "Копировать": in the dev window the clipboard write was refused (no focus), so the field was selected and the toast said "Хэш выделен: нажмите
   Ctrl+C". "Сохранить отчёт (JSON)": a toast with the path; the file is in `<sbx>\data\reports\`.
4. `<sbx>\suspect\gone.dll`: the not-on-disk strip, "файла нет на диске", Run (the policy value `1`), Services, AppInit (ОТКЛЮЧЕНО), "Найдено 3 ссылки".
   `\\server\share\x.exe` and `C:\`: the Russian refusal strips. The folder `<sbx>\suspect`: "О папке", no hash.
5. Back to the list and the button again: the last path and report are still there; "Проверить снова" works.
6. A Run value named `evil<U+202E>gnp.exe<U+200B>` with a command naming the agent, added by hand: the row shows `evil⟨U+202E⟩gnp.exe⟨U+200B⟩`.
Verified on 2026-12-02 with UI Automation (`ValuePattern`, `InvokePattern`, `ScrollItemPattern`) and `PrintWindow` screenshots: all of the above. Not
verified: an elevated window, the clipboard write with a focused window (or on another WebView2 version), the toast tooltips.

## Data model and export
`WhoReport { input, target, folder, spellings, notes, facts, found, unchecked, dropped, droppedUnchecked, elevated, createdMs }` is built on
request and **never stored**; the GUI keeps the last one in a slot only for the export. `ops::export_who` writes it to
`data_dir\reports\who-<createdMs>.json`. `unchecked` entries are `{ source, place, why, detail, count }` with `why` one of `denied`, `error`,
`tooLong`, `rights`, `fullPathOnly`. Notes: `notOnDisk`, `throughLink`, `isLink`, `cloud`, `denied`, `noDisk`, `subst`. Stage 5 records over its
caps go to `dropped`, its unreadable keys over its cap to `droppedUnchecked` (a small change from the plan, which put both into `dropped`).
Environment additions: `Folders.startup`, `Env.autoruns`, `ifeo`, `winlogon`, `appinit`, `app_compat`, `wmi`. `sysobj::tasks_counted` counts the
tasks the real reader skipped and `Task.dirs` holds each exec action's working folder (used by `who` only).

## Tests
- Unit (`who.rs`): `clean_input_table`, `drive_kind_table` (also SUBST chains), `names_table`, `b64_table`, `check_finds_encoded_commands`,
  `walk_long_short_links_and_denied`, `hash_known_values`, `only_the_target_and_startup_are_looked_at`, `every_disk_call_goes_through_look`,
  `task_text_joins_relative_programs`, `device_like_names`; `shortcuts::link_command_reads_program_and_arguments`.
- `tests/who.rs` (sandbox, `sandbox::seed_who`): every seeded place for `suspect\agent.exe` (15 hits), a missing file, a folder target, the sandbox
  is equal before and after (`snapshot`), refused inputs, the running test binary and its folder, JSON round trip, a file in System32,
  `find_no_disk` marks nothing missing.
- `tests/msix_ops.rs` `who_names_the_package`: a file in a package's data folder gets one `package` hit (family, name, full name); a file outside any package none.
- `seed_who` is separate from `seed` on purpose: `tests/services.rs` asserts that the seeded sandbox has no task once Notes' task is removed.
  `uni sandbox-seed` runs both.
- Read-only on the real machine: `cargo test -p uni-core --test real_system real_system_who -- --ignored --nocapture` (counts and milliseconds only).
- Lab: **not run** (owner's rule, docs/lab.md "When to run the lab": a report-only feature).

## Measurements
Owner's machine, 2026-12-02, not elevated, debug build for `real_system_who`. Counts only.

**Planner's probe.** Run: HKCU 9 values, HKLM64 1, HKLM32 0; RunOnce 0. Startup: user 2 `.lnk` plus `desktop.ini`, common `desktop.ini`. Services: 884
keys, 0 unreadable, 819 `ImagePath`, 234 `ServiceDll`, 4 `FailureCommand`, 4 `Parameters` keys denied, 0 with 8.3. Tasks via the API: 203
visible (86 exec actions, 56 with arguments), 0 with 8.3 or `-enc`; `TaskCache\Tree` and `System32\Tasks` are not readable without rights, so how
many tasks are hidden cannot be counted. IFEO: 36 subkeys, the same in both views, 0 `Debugger`. Winlogon: `Shell`, `Userinit`, `VmApplet`.
`AppInit_DLLs` set, `LoadAppInit_DLLs` = 0. WMI without rights: `ROOT\subscription` 1 filter, 1 consumer (0 command-line, 0 script), 1 binding;
`ROOT\default` and `ROOT\cimv2` readable, 0 consumers. Processes: 373; `QueryFullProcessImageNameW` works for 210, denied for 161 (41 ms); opening for
modules works for 185 and their 12,726 modules took 2.5 s (cut). Restart Manager without rights: `amsi.dll` 32 holders in 329 ms, `svchost.exe`
104 in 696 ms, `notepad.exe` 0 in 16 ms, `kernel32.dll` fails with error 6.

**`real_system_who`** (one run, `find` including the hash; `Ifeo/Denied 2` and `Service/Denied 4` are in every row, `Task/Rights 1` too):

| Target | ms | Hits per source | Notes |
|---|---|---|---|
| this test binary | 904 | Process 1 | hash present |
| `svchost.exe` | 1,588 | Firewall 167, Process 104, Service 256 | the four stage 5 sources `fullPathOnly`; hash present |
| System32 folder | 1,029 | AppCompat 1, AppPaths 2, Com 300, EventSource 300, Firewall 242, Handler 173, Ifeo 1, Process 51, Run 1, Service 300, Task 64, Winlogon 1 | 7,190 over the caps (`dropped`); `Process/Denied` 155 |
| a program's confirmed folder | 870 | AppCompat 1, AppPaths 2, Com 2, Handler 1 | |
| `Program Files` in its 8.3 spelling | 896 | AppCompat 40, AppInit 2, AppPaths 59, Com 297, EventSource 9, Firewall 81, Handler 268, Process 53, Run 3, Service 29, Task 7 | 13 over the caps; the 8.3 spelling is searched as written |
| a path that is not there | 854 | none | `notOnDisk`, hash `missing` |

WMI `ROOT\subscription` was read without an error in every row. A `find` takes about 0.9 s without a hash; the Restart Manager is the largest part for
big holders (`svchost.exe`).

## Not verified
The lab (not run, by the rule); that no network request leaves the process; the Restart Manager's version-resource reads, registry session keys and
event-log entries; an elevated window and how many tasks a standard user cannot see; OneDrive or ProjFS folders (the recall-attribute rule is from
the documentation); what Malwarebytes writes in its reports (final paths or paths through junctions); bidi labels with real data.

## Shortcuts
Each is a `// shortcut:` comment in the code.
1. Report only: no remove, kill or quarantine (`who.rs`).
2. No signature check (stage 5c, the owner's decision) (`who.rs`).
3. The walk stops at every junction, mount point and symbolic link and searches the rest as typed; reading the link's target (a `\??\X:\`
   substitute name on a local drive) would let it go on (`who.rs`, `walk`).
4. Caps: 64 KiB per text, 300 hits per source, 50 unchecked entries, 1,000 Startup entries, 4 GiB for the hash, 1,000 WMI consumers per namespace
   (`who.rs`).
5. Matching is lexical: mixed 8.3 spellings, hard links, copies, URL-encoding, escapes and runtime-built paths are missed; Base64 one level (`who.rs`,
   `names`).
6. `%VAR%` expands with our environment; another user's per-user paths are not (`who.rs`, `check`).
7. Places not read: other users (HKU, their Startup folders), Active Setup `StubPath`, `Command Processor\AutoRun`, Session Manager `BootExecute`,
   LSA and print providers, `RunOnceEx`, `StartupApproved` (disabled flags), BAM, MuiCache, UserAssist, task COM-handler actions (`who.rs`, `find`).
8. Processes: the Restart Manager only for an existing plain file with an ordinary name; otherwise image paths (161 of 373 unreadable without
   rights); no module enumeration; the Restart Manager fails for files every process loads (`kernel32.dll`: error 6) (`who.rs`, `processes`).
9. Tasks: only those the user may read; the number hidden cannot be counted without rights (`who.rs`, `tasks`).
10. A path that is not on disk is a file unless it ends with `\` (`who.rs`, `resolve`).
11. Stage 5 places: the long spellings only and never the disk, so a folder target's records do not say whether their file is gone (`who.rs`,
    `stage5`).
12. Startup scripts: the first 64 KiB, `SCRIPT_EXT` only; `.vbe` / `.jse` are not decoded (`who.rs`, `startup`).
13. The GUI keeps one report; no automatic before/after comparison (compare two exports) (`main.rs`, `app.js`).
14. A task's working folder is joined only to a program that does not start with a drive or `\` (`who.rs`, `task_texts`).
Also commented in the code: a folder swapped for a junction after the walk (`hash`), AppCompat keys (`app_compat`), no `CoInitializeSecurity` and
the 5 s WMI wait (`real_consumers`).

## Stage 5c: the signature check (not built; the owner decides)
Moved out because the check parses attacker bytes (PE headers, the certificate table, PKCS#7, X.509) in our process, and whether
`WinVerifyTrust` can be kept off the network is not measured: `WTD_CACHE_ONLY_URL_RETRIEVAL` is documented for revocation; whether it also stops AIA
fetches of missing intermediates (a URL the file's author chooses: `http://` or `file://\\host\` = SMB) and AuthRoot/disallowed CTL updates is not
verified, and `CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE` is not reachable through `WinVerifyTrust`. Revocation is off, and malware is often signed
with stolen certificates that were later revoked. If the owner wants it, the safe form is:
- opt-in only: a button "Проверить подпись" on the view; never automatic; never in an elevated process; PE files only through the in-box PE SIP
  (`pgKnownSubject` = `{C689AAB8-8E78-11D0-8C47-00C04FC295EE}`), on the handle that was hashed;
- flags: `WTD_UI_NONE`, `hwnd` = `INVALID_HANDLE_VALUE`, `WTD_REVOKE_NONE`, `WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL |
  WTD_DISABLE_MD2_MD4`, `WTD_STATEACTION_VERIFY` then `CLOSE`, `WINTRUST_ACTION_GENERIC_VERIFY_V2`; feature `Win32_Security_WinTrust`;
- the status text itself says "отзыв сертификата не проверялся"; no "без сети" anywhere until measured; catalog signatures stay unchecked;
- measurement before any network claim, one of: a self-made CA and leaf with an AIA of `127.0.0.1` and a loopback listener that must see no
  request; a child process in an AppContainer without network capabilities (about 200 lines; creating the profile changes system state); a one-time
  lab run with `pktmon`.

## Next steps
Stage 5c (signature, if the owner wants it); following a local junction by reading its substitute name; catalog signatures; the places in
shortcut 7 (Active Setup, AutoRun and BootExecute are about 3 lines each); other users' autoruns (read-only HKU of signed-in users, as
docs/profiles.md does); reading more through the helper (protocol change, needs a critic); an automatic before/after diff.

## The collect sink (3j, docs/orphans.md)
`Who` has an optional `collect` sink: when set, `who::feed(env)` runs every place reader (services, tasks, Run keys, Startup, WMI, IFEO, Winlogon, AppInit, App Paths and the handlers read through `references`) and hands each text it would have matched to the sink instead of matching a target; it returns `Fed {texts, unchecked, failed}`. `failed` counts places that could not be read whole, which makes the 3j report incomplete. `who::find` is unchanged: a golden test (`who_find_unchanged_on_seed_who`, `tests/fixtures/who-golden.json`) guards it (the count of unreadable processes, which varies with the host, is zeroed in the comparison), and `feed_touches_no_disk_and_sees_every_place` checks the feed.
