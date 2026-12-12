# Other users' leftovers (report only)

A program installed for the whole machine leaves settings in every user's profile, not only the current one. After its uninstaller ran, the leftover
scan also reports what it finds in the other users' profiles. It is a report: nothing in another user's profile or hive is ever removed, moved,
restored, loaded or written. Core: `crates/core/src/profiles.rs`; GUI: the "Другие пользователи" card in the review (`ui/app.js`).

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
  into the confirmed install folder. Only for a user who is signed in: their hive is already loaded under HKEY_USERS.
- **Evidence** reuses `ExactName`, `PublisherMatch`, `RefersToInstallDir` and `UserDataLikely` with the existing weights, for the tooltip text only. There is
  no score, no tier and no selection: a tier would suggest "safe to delete".

## Access states (`ProfileAccess`)
| Value | Folders | Registry |
|---|---|---|
| `read` | listed | the hive is loaded and was read |
| `notLoaded` | - | the user is not signed in; their hive is never loaded (see below), so their own copy of the program cannot be ruled out |
| `noAccess` | not enough rights (the unelevated GUI preview always gets this for a real second user) | the same |
| `skipped` | the profile was not looked at (`detail` says why) | the same |

`hive_access` maps the open error: NotFound is `notLoaded`, PermissionDenied is `noAccess`, anything else is `skipped` with its text.

## Own copy and claimed names
- A per-user program of another user is not a leftover. For a signed-in user their per-user Uninstall entries are listed (`list_apps` on a cloned `Env`
  whose `uninstall_roots` is their hive). If any entry's name variants meet the target's, the profile gets `own_copy` and nothing is listed for it.
- A settings name that another program uses is not reported: every other listed program's name pairs, plus that user's own per-user programs while
  they are signed in (`profiles::claimed`: the same name, or a name inside it). So are folders that hold or lie inside that user's per-user install folders.

## Never loading a hive: the three alternatives
1. `RegLoadKey` of the real `NTUSER.DAT`: **rejected.** It needs SeRestore and SeBackup, replays the hive's logs into their file, locks it (their next
   sign-in gets a temporary profile) and stays loaded after a crash until the next restart.
2. Copy `NTUSER.DAT` and its logs into the protected store and open the copy with `RegLoadAppKey`: private, unloads when the handle closes or the process
   dies, never touches their file. **Tried as step A2: Windows refuses a real hive this way** (see "A2: abandoned").
3. Parse the regf format ourselves or add the `nt-hive` crate: **rejected** (a new crate, or about 500 lines parsing attacker-controlled data in an
   elevated process).

The code never calls `RegLoadKey`, `RegLoadAppKey` or `RegUnLoadKey`; the check is `grep -rnE "RegLoadKey|RegLoadAppKey|RegUnLoadKey|RegUnloadKey" crates src-tauri`,
which must print nothing.

### A2: abandoned (2026-11-26, owner's decision; back on the list since 2026-12-04, docs/roadmap.md item 10)
- **Measured in the lab guest** (build 26100, runs 20261126-000810 and 20261126-145938, a signed-out second account): `RegLoadAppKey(KEY_READ,
  REG_PROCESS_APPKEY)` on a byte-exact copy of a real `NTUSER.DAT` fails with 1009 (`ERROR_BADDB`), with and without its zero-length logs. The base
  block was healthy (equal sequence numbers, version 1.5, checksum correct). The likely cause, confirmed only by exclusion, is the application-hive rule
  that all keys share one security descriptor. Synthetic hives made by an application hive load fine, so fixture tests alone do not show this.
- **`offreg.dll` reads the same copy** (`OROpenHive` returned 0, the values were correct, the copy was not modified or held open).
- **Not taken:** the reader would run in the elevated process on a file another local user can craft. The gain is small for a report-only feature (a
  signed-out user's program key, `Run` value and own-copy detection). Options if it is ever needed: that library in a restricted child process (low
  integrity, a memory-limited job, a timeout), with a marker so a hive that crashed a read is not read again. `RegLoadKey` of a copy is worse: while it is
  mounted its keys carry the other user's permissions, so they can hold a handle and block the unload.
- The unmerged branch `claude/profiles-a2` holds the application-hive reader; it does not work on real hives.
- **Second attempt, rejected by the owner (2026-12-12).** Roadmap item 10 built the restricted-child option: an admin-only copy of the hive read
  with `offreg.dll` in the signature worker's AppContainer (shelved on `claude/offline-hives`, fbead71, never merged). A host test showed the blocker:
  our share-read handle with an RH oplock is not broken by an open that conflicts with it (write access or deny-read sharing, which the kernel's hive
  load asks for): that open fails at once with a sharing violation, so a sign-in during the copy can get a temporary profile. Sharing write and delete
  would break the rule above; the owner dropped the feature. A read from a VSS shadow copy is the only way back if it is ever needed.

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
- **Forced removal is unchanged:** `force.rs` rule 3 already refuses a pick inside another user's profile (Public included).

## Data model and downgrade
`Plan.other_users: Vec<OtherProfile>` (`otherUsers`, absent from the JSON when empty, so plans for per-user programs, forced removals and single-user
machines are byte-identical). `OtherProfile { sid, path, folders, registry, detail?, ownCopy?, found }`; `OtherItem { id (ops::target_key), target, size,
evidence }`; `Hive::Hku` serializes as `"hku"` and its ids start with `hku64:`. `Plan` and `Operation` have no `deny_unknown_fields`, so an older build
ignores the field, and it never deserializes `hku` because nothing stores an HKU target in an operation. No schema bump.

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
- **Signed-out users' hives:** not planned (see "A2: abandoned").
- **B: removal: rejected by the owner (2026-12-12)**, "not a priority; keep only showing the information about other accounts' leftover files". The prerequisites below stay as the record of why it is hard. (Was: deferred, RISK HIGH.) Prerequisites: (1) handle-based moves: the other user is a real security principal who can swap a folder for a
  junction between check and move, so the helper's path-based move (elevation shortcut 10, TOCTOU) would become a cross-user attack; (2) per-user
  known-folder blocks (Documents, Desktop, OneDrive and browser folders come only from that user's `User Shell Folders`); (3) BlockCodes for "a signed-in
  user", "service, Default, Public, temporary, .bak, mandatory, roaming"; (4) a safe way to read and write a signed-out user's hive (none today, see "A2: abandoned"); (5) ids carrying `hku...` and other-profile
  paths, backups in the protected store, a restore that writes into another user's profile, and a lab with kill points around hive load and unload.

## Tests
- Unit: `registry.rs` (the guard), `env.rs` (trees), `profiles.rs` (tables: machine-wide, SID, ProfileList entry, claimed names, error mapping), `ops.rs` (`hku64:` id).
- `crates/core/tests/profiles.rs` (sandbox: bob signed in, carol not; both under `users\`, hive stand-in under `<tag>\Users\<SID>`): the report and its ids,
  skipped and unlisted entries, own copy, a claimed name, no section for a forced removal, apply and restore leave both profiles and both stand-in keys equal, a zone
  redirected into a profile is blocked. `tests/ops.rs`: a tampered plan into another profile is blocked.
- Real machine, read-only: `real_system_profiles` prints counts only (no names, paths or SIDs) and asserts that our own SID is not listed, every listed SID
  is a user SID, no candidate lies in a listed profile and the guard refuses a write-capable open of our own hive. `real_system_preview_dump` writes
  `<id>\tOTHER\t<profiles>\t<findings>` only when a section is non-empty.

## Unproven
`noAccess` on a real multi-user host (the mapping is a unit test); domain, Entra ID, roaming, mandatory, temporary and `.bak` profiles (fixtures only);
moved profiles and redirected AppData; the GUI plus the real helper with a real second profile (the owner's machine has none); hundreds of profiles.

## Shortcuts (each is a `// shortcut:` comment)
1. Report only: removal needs handle-based moves, per-user known-folder blocks and safe hive access first (`profiles.rs`).
2. Signed-out hives are never read, so their registry and a per-user copy are unknown; upgrade: only if needed, see "A2: abandoned".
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
13. (`registry.rs`) The guard covers `open` and `create`; only `profiles.rs` holds HKU handles.
14. (`lab/guest/run.ps1`) Lab: two local accounts only (one signed in, one signed out), created with `net user` and started with `Start-Process -Credential`; no domain, Entra or roaming profile.

## Measurements
(2026-11-25, the owner's single-user machine, not elevated, debug build)
- `ProfileList`: 5 keys, 1 user SID, 0 `.bak`. Preview of all 289 listed programs (hidden included): 0 sections, 0 findings.
- Preview dump of 100 programs, 2319 lines: identical before the change, after the protected trees and after the report-only findings (no `OTHER` line).
- Lab: the `other-users` guest run took 35 s (driver.json, run 20261125-224854).
