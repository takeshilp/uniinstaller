# Other users' leftovers (report only)

A program installed for the whole machine leaves settings in every user's profile, not only the current one. After its uninstaller ran, the leftover
scan also reports what it finds in the other users' profiles. It is a report: nothing in another user's profile or hive is ever removed, moved,
restored or written, and no other user's hive file is ever loaded. A signed-in user's hive is read where Windows loaded it (HKEY_USERS); with rights, a signed-out
user's hive is read from a private copy (A2, below). Core: `crates/core/src/profiles.rs` and `hive.rs`; GUI: the "Другие пользователи" card in the review (`ui/app.js`).

## What is read, and when
- **When:** only for a program whose every source is HKLM (`profiles::machine_wide`) and not for a forced removal. A mixed HKLM and HKCU entry fails
  closed (no section). The sandbox has only HKCU, so it counts every program as machine-wide (the only way to test the section there).
- **Which profiles:** the subkeys of HKLM `ProfileList` (`Env::profile_list`; the sandbox stand-in is `<tag>\ProfileList`). Skipped silently:
  names ending in `.bak`, anything that is not `S-1-5-21-` (local, domain, Microsoft account) or `S-1-12-1-` (Entra ID), our own SID, and the entry
  whose folder is our own profile. Service, virtual, IIS, DWM and system SIDs therefore never appear. SIDs come from HKLM only, never from a folder name.
- **Skipped with a reason** (`OtherProfile.detail`, English): a `.bak` twin exists, State has the mandatory (0x1) or temporary (0x800) bit, no or empty
  `ProfileImagePath`, a variable other than `%SystemDrive%`, a path that is not a local folder, the same folder as another entry, a folder that cannot
  be read, a link or a file instead of a folder, an alias (8.3 name, junction, SUBST) in the path.
- **Folders:** `AppData\Roaming`, `\Local` and `\LocalLow` of the profile, each a real, canonical directory. Exact names only (`<name>` and
  `<publisher>\<name>`, every name variant, as the main scan does), never `Microsoft` or `Packages`, never Documents, Desktop, OneDrive or browser
  data. The walk never descends reparse points; a found folder that is a link is not reported.
- **Registry:** `HKEY_USERS\<SID>\Software\<name>` and `\<publisher>\<name>` (the main scan's `data_key` rule), and `Run` values whose text points
  into the confirmed install folder. For a signed-in user from HKEY_USERS; for a signed-out user from a private copy of `NTUSER.DAT`, only when the process
  is elevated with the protected store open (helper, elevated GUI, lab) or in the sandbox. The unelevated preview says `notLoaded`.
- **Evidence** reuses `ExactName`, `PublisherMatch`, `RefersToInstallDir` and `UserDataLikely` with the existing weights, for the tooltip text only. There is
  no score, no tier and no selection: a tier would suggest "safe to delete".

## Access states (`ProfileAccess`)
| Value | Folders | Registry |
|---|---|---|
| `read` | listed | HKEY_USERS (signed in) or a private copy of the hive (signed out) was read |
| `notLoaded` | - | the user is not signed in and this process may not copy their hive (no rights: the unelevated preview; or a debug build), so their own copy of the program cannot be ruled out |
| `noAccess` | not enough rights (the unelevated GUI preview always gets this for a real second user) | the same; `detail` names the hive file |
| `skipped` | the profile was not looked at (`detail` says why) | the hive was not read (`detail` says why, for example "the copy cannot be opened as a hive", a file in use, a link, over 256 MB) |

`hive_access` maps the open error of HKEY_USERS: NotFound is `notLoaded` (then `signed_out` tries the copy), PermissionDenied is `noAccess`, anything else is `skipped` with its text.

## Own copy and claimed names
- A per-user program of another user is not a leftover. For a user whose hive was read their per-user Uninstall entries are listed (`profiles::their_apps`
  over their `UserHive`, the same `inventory::read_app`). If any entry's name variants meet the target's, the profile gets `own_copy` and nothing is listed for it.
- A settings name that another program uses is not reported: every other listed program's name pairs, plus that user's own per-user programs when their hive
  was read (`profiles::claimed`: the same name, or a name inside it). So are folders that hold or lie inside that user's per-user install folders.

## Signed-out users (A2): a private copy
Decisions (the alternatives were weighed in the A2 plan):
- **Copy plus `RegLoadAppKey(KEY_READ)` on the copy** (`hive.rs`). Rejected: `RegLoadKey` of the real file (needs SeRestore and SeBackup, replays the logs into their file, locks it so their
  next sign-in gets a temporary profile, stays loaded after a crash); an own regf parser or the `nt-hive` crate (a new crate, or about 500 lines parsing attacker data while elevated);
  `offreg.dll` (not guaranteed in System32, no log replay; the fallback if the lab ever refuses the chosen way); a VSS snapshot (heavy).
- **Who may copy:** `hive::may_copy(sandbox, protected, elevated)` = the sandbox, or an elevated process whose `data_dir` is the opened protected store. A debug build never has the protected
  store (`store::open` refuses), so it can never copy a real hive. Unelevated code could not read the file anyway, and the copy must not land in a user-writable place.
- **Where:** `<data_dir>\hive-tmp\<32 hex>\NTUSER.DAT` plus logs. Real system: `hive-tmp` is created with `store::root_sddl()` (SY and BA full control, no user ACE, protected) and checked by
  `store::check_dir(.., None)` before every use (fail closed, no repair). Sandbox: `<root>\data\hive-tmp`, no DACL. Not `store::dir` (a test env's `data_dir` is a bare temp dir) and not `%TEMP%`
  (user-writable: a planted junction, and same-user code could read the copy) and not `<store>\<SID>` (it has the user's read ACE).
- **How:** the source is opened read-only, shared for reading only, with `FILE_FLAG_OPEN_REPARSE_POINT`; checked by handle (not a reparse point, one link, `GetFinalPathNameByHandle` equals the expected
  path, size within the cap); copied from that handle with a byte cap into a `create_new` file. The hive and `.LOG1`/`.LOG2` (a missing log is skipped) share one budget of 256 MB; a hive
  under 4096 bytes is not a hive. `UserHive::copy_of` then opens the copy as an application hive with `KEY_READ` (`REG_PROCESS_APPKEY`: never under HKEY_USERS, unloaded when the last
  handle closes or the process ends). The kernel may replay logs into the COPY and write next to it; that is our file. `UserHive` field order closes the hive before `WorkDir` deletes the folder
  (retried for 2 s; a later `work_dir` call sweeps entries older than 10 minutes).
- **One read path:** `UserHive` serves a signed-in user (`loaded`, through `registry::open` and its HKEY_USERS guard) and a copy (`copy_of`); every key is opened with `KEY_READ` below the user's HKEY_USERS path.
  No data model change: `registry: read` covers the copy, `detail` explains a registry that was not read.
- `hive::create_new(path, fill)` makes a NEW application hive (a missing file is created, no privilege): the tests' and the sandbox's stand-in for NTUSER.DAT. It refuses when the file or its logs exist.
  `RegSaveKeyEx` would need SeBackupPrivilege, which a filtered token lacks.

**The rule (CLAUDE.md rule 1) allows exactly one loader**, `crates/core/src/hive.rs`, working on a private copy (plus the new fixture hives). The checks:
- `grep -rnE "RegLoadKey|RegLoadAppKey|load_app_key|RegUnLoadKey|RegUnloadKey|RegSaveKey|RegRestoreKey|RegReplaceKey|NtLoadKey" crates src-tauri | grep -v '^crates/core/src/hive.rs:'` prints nothing;
- `grep -rnE "load_app_key\(" crates src-tauri` prints nothing (the `KEY_ALL_ACCESS` helper is never used);
- the unfiltered grep shows `load_app_key_with_flags` exactly twice in `hive.rs` (`copy_of`, `create_new`), plus comments.
The API names never appear outside `hive.rs`, not even in comments or test names ("application hive" is written instead).

Edge cases (all fail closed, as Skipped with a detail unless noted): signs in after our HKEY_USERS check (the kernel holds the file: a sharing violation); signs in during the copy (the
window of milliseconds, shortcut 15, unmeasured); logs missing (skipped silently, the hive loads); a log that is a link (the whole read is Skipped); NTUSER.DAT missing, empty, under 4 KB, garbage or truncated
(a truncated file may load partially: measured below); over 256 MB or growing while read; a symlink, hard link or folder named NTUSER.DAT, a junction or 8.3 name in the path; two scans at once (separate
folders); a crash (the kernel unloads the hive, the files wait for a sweep); `hive-tmp` squatted or with a wrong DACL (`check_dir` fails, Skipped "no private folder ..."); unelevated or a debug build (`notLoaded`, as before).

Threat model. The helper protocol is unchanged and ids-only: SIDs and folders come from HKLM `ProfileList` (admin-writable only), the file name is fixed, no request names a path or a SID. A hijacked
helper connection (same-user code) can trigger a `Scan` and read the reply, as it already could; the reply now also shows, for signed-out users, which exact-name settings keys exist in their hive, the Run
values that point into the program's folder with their command text, and the name of their per-user copy of the program (the same it learns for signed-in users; the plan is also readable in the store,
elevation shortcut 7). It cannot choose the file, keep the copy (no user ACE, deleted after the read), load a hive in place or write to any user's hive. The other user controls the bytes of their file; those
reach the kernel's application-hive loader, which that user can already call on their own files without privilege; our code reads them as untrusted strings with `KEY_READ`. A registry link inside the
copy can at worst misattribute a report line. Plan binding is unchanged (findings are not candidates).

## Invariants
- **Findings are never candidates.** They live in `Plan.other_users`, so `ops::apply`, restore, the helper protocol (ids only), plan binding and the
  elevated-store rule cannot reach them, and none of them changed.
- **HKEY_USERS is read-only in code.** `Hive::Hku` exists; `registry::open` and `registry::create` refuse any access beyond `KEY_READ` for it with
  `PermissionDenied` and `USERS_READ_ONLY`, before Windows sees the call. `delete_key`, `delete_value`, `write_value`, `restore_node` and
  `restore_value` all go through those two. Test `users_hive_is_read_only`; the real-machine test checks it on our own hive.
- **Other profiles are protected trees.** `Folders::build` adds every plain folder in UserProfiles except our own profile and Public (other users and
  Default; junctions such as `All Users` are skipped). Before this, a path inside another profile was blocked only because it lay outside every
  zone: a machine-wide entry whose InstallLocation was inside another profile was accepted, and in the elevated helper a same-user write to `HKCU\...\User Shell Folders`
  that moved `AppData` into another profile made it a zone. Both now give `ProtectedPath` (tests `other_profiles_are_protected_trees`,
  `tampered_plan_into_other_profile_is_blocked`, `a_zone_redirected_into_another_profile_is_blocked`). `FOLDERID_Profile` is a fixed known folder
  (token based) and cannot be redirected. `PUBLIC` can be overridden from `HKCU\Environment`, but the helper refuses that (exit 6), and an
  unelevated GUI cannot read other profiles anyway.
- **No real hive is ever loaded, and `UserHive` is read-only.** Only a private copy (or a new fixture hive) is loaded, only from `hive.rs`; every key is opened with `KEY_READ`; the user's own file is only opened
  for reading. Tests: `crates/core/tests/hive.rs` (the original's bytes, size and mtime are equal after a read) and `apply_and_restore_never_touch_other_profiles` (carol's hive bytes too).
- **Forced removal is unchanged:** `force.rs` rule 3 already refuses a pick inside another user's profile (Public included).

## Data model and downgrade
`Plan.other_users: Vec<OtherProfile>` (`otherUsers`, absent from the JSON when empty, so plans for per-user programs, forced removals and single-user
machines are byte-identical). `OtherProfile { sid, path, folders, registry, detail?, ownCopy?, found }`; `OtherItem { id (ops::target_key), target, size,
evidence }`; `Hive::Hku` serializes as `"hku"` and its ids start with `hku64:`. `Plan` and `Operation` have no `deny_unknown_fields`, so an older build
ignores the field, and it never deserializes `hku` because nothing stores an HKU target in an operation. No schema bump. A2 adds no field.

## GUI (`ui/app.js` `otherUsersCard`, `ui/strings.js`)
- The review (after an uninstall and in the preview) ends with a card "Другие пользователи" when `plan.otherUsers` is not empty: the tile with the People glyph,
  "2 профиля · найдено: 5" in the size slot and a badge "ТОЛЬКО ОТЧЁТ". The header total, the selection, the bar and the group cards do not change.
- Expanded (the existing `expand` handler, group `otherUsers`): per profile a line "Пользователь <folder name>" (the SID when the path is empty), note lines (folders
  not read, registry not read, own copy, or "Остатков не нашли."), then one row per finding: name, where, the evidence texts joined with " · " (a tooltip lists the points)
  and the size for folders. **No checkbox and no "open folder" button anywhere in the card**, and everything goes through `esc()`.
- Skipped profiles are listed too, with the English `detail` in parentheses (open question 2 of the plan: yes).
- Not shown: findings in the result and history views; the card has no part in "Удалить выбранное".

Manual walk (sandbox only, ПЕСОЧНИЦА pill; UI Automation, `PostMessage` clicks on the render child, PrintWindow screenshots). Verified on 2026-11-25:
1. Sandbox Notes -> "Предпросмотр остатков": the card collapsed, "2 профиля · найдено: 5", the header total 3,8 КБ (the same as without the card).
2. Expanded: bob with 4 rows (Software key with "ссылается на папку установки", Local and Roaming folders, the Run value), carol with the "Реестр не проверен" line and 1 row;
   no checkbox in the card.
3. Sandbox Suite preview: both profiles say "Остатков не нашли." (carol also has the "Реестр не проверен" line).
4. Notes: "Запустить деинсталлятор" -> the review shows the card (5 found, total 3,8 КБ) -> "Удалить выбранное" -> the result (4 removed) -> "Восстановить всё". A listing of
   bob's and carol's folders (path, size, mtime) plus `reg query /s` of the `Users` and `ProfileList` stand-ins was identical before, after the apply and after the restore.
5. Own copy: `reg add "HKCU\Software\uniinstaller-tests\sandbox\Users\S-1-5-21-1000-1000-1000-1101\Software\Microsoft\Windows\CurrentVersion\Uninstall\BobNotes" /v DisplayName /d "Sandbox Notes" /f`
   -> the preview says "У этого пользователя программа установлена отдельно («Sandbox Notes»)…" for bob, no rows, "найдено: 1" (carol's folder); then `reg delete` of that key.
6. Real system (no sandbox variable): not opened in the GUI. `real_system_profiles` previews all 289 listed programs through the same `ops::preview`: no section, so no card on this single-user machine.

## Lab (`other-users`, rule 22 of `docs/lab.md`)
Windows Sandbox guest, elevated like every lab scenario: `labmachine.exe` (a plain per-machine program) is installed, two local accounts are created with `net user` and started through
`Start-Process -Credential -LoadUserProfile`; bob stays signed in, carol signs in and out. Proven on the real ProfileList and HKEY_USERS shapes: the scan lists exactly two profiles (`C:\Users\unibob`, read / read, with
the Roaming folder, the `HKU\<SID>\Software\Lab Vendor\Lab Machine` key and the `Run` value; `C:\Users\unicarol`, read / `notLoaded`, with the Roaming folder only); nothing in either profile or in HKEY_USERS
is a candidate; files and keys of both users are equal before the scan, after the apply and after the restore. Run 20261125-224854: PASS; the full run 20261125-224954: 16 PASS, every other row equal to the previous full run.
Not proven there: `noAccess` (the guest token is an elevated administrator), a profile loaded by someone else's sign-in while we scan, domain and Entra accounts.

## Next steps
- **A2: signed-out users.** Done (this document). Left over: a preview request in the helper, so the unelevated GUI can show it (shortcut 2).
- **B: removal** (deferred, RISK HIGH). Prerequisites: (1) handle-based moves: the other user is a real security principal who can swap a folder for a
  junction between check and move, so the helper's path-based move (elevation shortcut 10, TOCTOU) would become a cross-user attack; (2) per-user
  known-folder blocks (Documents, Desktop, OneDrive and browser folders come only from that user's `User Shell Folders`); (3) BlockCodes for "a signed-in
  user", "service, Default, Public, temporary, .bak, mandatory, roaming"; (4) hive access without loading a real hive (A2: done for reading; writing a hive stays forbidden); (5) ids carrying `hku...` and other-profile
  paths, backups in the protected store, a restore that writes into another user's profile, and a lab with kill points around hive load and unload.

## Tests
- Unit: `registry.rs` (the guard), `env.rs` (trees), `profiles.rs` (tables: machine-wide, SID, ProfileList entry, claimed names, error mapping), `ops.rs` (`hku64:` id).
- `crates/core/tests/hive.rs` (unelevated, temp dirs, a new application hive as the sample): a copy is read and the original is untouched, no copy folder is left, `create_new` refuses an existing file,
  garbage, empty, short and truncated hives, hard link, junction, folder and symlink (skipped without the privilege), size cap across hive and logs, a file in use, the work-folder gate and the sweep.
  Unit: `may_copy_table`.
- `crates/core/tests/profiles.rs` (sandbox: bob signed in, carol not; both under `users\`, bob's hive stand-in under `<tag>\Users\<SID>`, carol's registry in `users\carol\NTUSER.DAT`): the report and its ids,
  skipped and unlisted entries, own copy, a claimed name, no section for a forced removal, apply and restore leave both profiles, carol's hive bytes and both stand-in keys equal, a zone
  redirected into a profile is blocked, `signed_out_hive_problems` (garbage hive, missing file, own copy found inside the copy). `tests/ops.rs`: a tampered plan into another profile is blocked.
  `tests/scan.rs` `dry_run_is_read_only` skips our data folder (the scratch folder of copies lives there), as the other tree snapshots do.
- Real machine, read-only: `real_system_profiles` prints counts only (no names, paths or SIDs) and asserts that our own SID is not listed, every listed SID
  is a user SID, no candidate lies in a listed profile, the guard refuses a write-capable open of our own hive, and `hive::work_dir` is `None` (an unprotected process never copies). It also prints the sizes (MB) of OUR OWN
  NTUSER.DAT and logs from metadata. No other user's hive file is read on that machine. `real_system_preview_dump` writes
  `<id>\tOTHER\t<profiles>\t<findings>` only when a section is non-empty.

## Unproven
`noAccess` on a real multi-user host (the mapping is a unit test); domain, Entra ID, roaming, mandatory, temporary and `.bak` profiles (fixtures only);
moved profiles and redirected AppData; the GUI plus the real helper with a real second profile (the owner's machine has none); hundreds of profiles.
A2 specifically: a dirty hive that needs log replay; a sign-in during the copy; `noAccess` from the copy; domain, Entra, roaming and FSLogix/UPD hives; hives near the cap; the real helper process
(the guest scans with `uni-lab scan`: the same core with a protected env); the GUI with a real second user; UAC split tokens.

## Shortcuts (each is a `// shortcut:` comment)
1. Report only: removal needs handle-based moves and per-user known-folder blocks first; writing another user's hive would need their real file loaded, which stays forbidden (`profiles.rs`).
2. A signed-out user's hive is read only by an elevated process with the protected store open (helper, elevated GUI, lab) or in the sandbox; the unelevated preview says `notLoaded`; upgrade: a preview request in the helper (`profiles.rs`).
3. Only `AppData\{Roaming,Local,LocalLow}`; User Shell Folders redirects are not followed.
4. Only exact-name folders and keys, and Run values into the confirmed folder; no other users' shortcuts, App Paths, services or trace evidence.
5. Other programs claim names by settings name only, plus that user's per-user programs and folders while signed in.
6. The folder name is shown, not the account (`LookupAccountSid` could reach a domain controller).
7. Per-user programs and forced removals get no section; the sandbox counts every program as machine-wide.
8. Other users' REG_EXPAND_SZ values expand with our environment.
9. Every scan re-reads every profile; cache it per session if a machine has hundreds.
10. An unreadable `ProfileList` gives no section.
11. The GUI preview runs without rights, so it shows "no access"; only the helper or an elevated scan reads other profiles.
12. (`env.rs`) Moved profiles outside UserProfiles, and profiles created after the start, are not protected trees.
13. Moved to 20.
14. (`lab/guest/run.ps1`) Lab: two local accounts only (one signed in, one signed out), created with `net user` and started with `Start-Process -Credential`; no domain, Entra or roaming profile.
15. (`hive.rs`) The source is open (read, shared for reading only) while it is copied; a sign-in that starts in those milliseconds may fail to load the user's hive and Windows may give a temporary profile; upgrade: an oplock that breaks on another open, or a VSS snapshot.
16. (`hive.rs`) NTUSER.DAT plus logs above 256 MB is not read; raise it after a measurement of real hives.
17. (`hive.rs`) A copy left by a crashed or killed process stays in the admin-only `hive-tmp` until a later signed-out read sweeps entries older than 10 minutes.
18. (`hive.rs`) `.blf` and `.regtrans-ms` are not copied, so a user's pending registry transactions are not seen.
19. (`hive.rs`) A hive file in use is Skipped even when the user just signed in; the next scan reads it from HKEY_USERS.
20. (`registry.rs`, `hive.rs`) `UserHive::open` and the HKEY_USERS guard give `KEY_READ` handles, but a returned winreg key could still open a subkey for writing; only `profiles.rs` uses `UserHive` and it only reads (on a copy such a write would land in the copy, which is deleted).

## Measurements
(2026-11-25, the owner's single-user machine, not elevated, debug build)
- `ProfileList`: 5 keys, 1 user SID, 0 `.bak`. Preview of all 289 listed programs (hidden included): 0 sections, 0 findings.
- Preview dump of 100 programs, 2319 lines: identical before the change, after the protected trees and after the report-only findings (no `OTHER` line).
- Lab: the `other-users` guest run took 35 s (driver.json, run 20261125-224854).

(2026-11-26, A2, the same machine, debug build, unelevated; printed by `tests/hive.rs` and `real_system_profiles`)
- A new application hive file (`create_new`, no privilege) is 8192 bytes with `.LOG1` and `.LOG2` of 8192 bytes each; it unloads within the 2 s poll. While a copy is loaded the copy folder holds the same three files (sizes unchanged;
  the kernel keeps them open, so they cannot be read, only listed); after the handle closes the folder is deleted at once.
- Not hives: 64 KB of 0xAB fails with "the copy cannot be opened as a hive" (os error 1017); the first 4096 bytes of a real hive fail the same way (os error 1009, "the registry database is corrupt"), so a truncated hive is refused, not partly read.
  A file held exclusively fails with a sharing violation (os error 32). The file symlink case was skipped (error 1314, no privilege); hard link, junction and folder are refused.
- Our own hive on this machine: NTUSER.DAT 9.8 MB, LOG1 2.3 MB, LOG2 3.1 MB (metadata only), far below the 256 MB cap. `real_system_profiles`: 289 programs, 0 sections, 0 findings; `work_dir` is `None` unelevated.
- Preview dump of 100 programs, 2322 lines: byte-identical before and after A2. `cargo test --workspace`: 252 passed before, 261 after (7 in `tests/hive.rs`, 1 unit, 1 in `tests/profiles.rs`), about 70 s both times.
