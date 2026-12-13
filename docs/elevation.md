# Elevation and the protected store

Stage 2, feature 5. Slice 1a: the protected store and the rule below. Slice 1b: a narrow elevated helper (the same exe run with `--helper`) that replaces "restart as administrator"; its section follows the store.

## Rule
**An elevated process changes the system only through the protected store; user-store operations are read-only there.**
- The protected store is `<ProgramData>\uniinstaller\<user SID>`, created with an exact admin-only DACL (below). The sandbox stand-in is `<sandbox root>\pstore`, without a DACL.
- `ops::elevated_store_ok(sandbox, protected, elevated) = sandbox || protected || !elevated` is the whole rule. `ops::store_guard(env)` applies it, and `ops::guard(env)` (the debug rule first, then
  the store rule) is the first line of `begin`, `begin_forced`, `run_native`, `apply`, `apply_seen`, `close_and_retry`, `restore` and `trace::install`. `scan_leftovers`, `remind_after_reboot`
  and `lock_holders` call `store_guard` only (they run in debug builds on the real system, as before).
- `trace::find_for`, the only journal reader, applies `store_guard` too: an elevated process never reads a journal of the user store, not even for a card or a preview (docs/tracing.md, Integrity).
- `Env.protected` is set only by `store::open`. `Env::system()` and `Env::sandbox()` never set it, so an elevated process that has not opened the store is refused everywhere.
- The GUI (`src-tauri/src/main.rs`, `stores()`): an elevated process on the real system opens the store and uses it as its own store; the user store becomes the "other" store (read only). A process
  without rights keeps the user store and reads the protected store through `store::reader` (creates nothing) so that History lists operations made with rights. `route()` sends every command to the
  store that holds the operation: a protected operation without rights goes through the helper (`Route::Helper`; with no helper connected the answer is `helper::NEEDED`), an operation of the user store
  in an elevated process is refused by the core with `ELEVATED_USER_STORE`. An elevated GUI (started "Run as administrator") still works, on the protected store; there is no restart button any more.
- `Operation.protected` (`serde(default, skip_deserializing, skip_serializing_if = "is_false")`) is set by the GUI after loading, never stored: manifests stay byte-identical, no schema bump.
- `uni-lab` in the Windows Sandbox guest (elevated) opens the store in `lab_env()`; the guest's whole flow therefore runs on a real protected store in a real ProgramData.

## Trust root
The per-user install folder `%LOCALAPPDATA%\Uniinstaller`. On a machine that elevates without a prompt (the owner's, below) any same-user writer can replace that exe or simply elevate itself, so the
store protects against **other users and against code that only writes data** (it cannot steer an elevated restore or apply through user-writable manifests, backups, payloads or journals). It does not
protect against active same-user malware. It keeps the invariant ready for a per-machine, signed install (the upgrade; shortcut 1).

## The store and its DACL
- `store::root_sddl()` = `O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;OW)`; `user_sddl(sid)` adds `(A;OICI;0x1200a9;;;<sid>)`. Owner Administrators (`O:BA` needs an enabled Administrators
  group, so a non-elevated process cannot create the store: error 1307, intended), no inheritance, SYSTEM and Administrators full control, **OWNER RIGHTS read and execute** (without that ACE the owner would
  keep an implicit WRITE_DAC), the user read and execute on `<SID>` so own history is readable without a prompt.
- `store::open(env)` on the real system, in order (fail closed, no repair, nothing is ever reset):
  1. refuse in a debug build (`DEBUG_NO_STORE`): `tauri dev` and tests never write under the real ProgramData;
  2. `system_env()`: the environment variables `SystemRoot`, `windir`, `SystemDrive`, `ProgramData`, `ALLUSERSPROFILE` and `PUBLIC` must agree with `GetSystemWindowsDirectoryW` and the raw
     `ProgramData` and `Public` values of HKLM `...\Windows NT\CurrentVersion\ProfileList` (REG_EXPAND_SZ, `%SystemDrive%` expanded), and the six Program Files names (`PF_VARS`: `ProgramFiles`,
     `ProgramFiles(x86)`, `ProgramW6432`, `CommonProgramFiles`, `CommonProgramFiles(x86)`, `CommonProgramW6432`) with the raw values `ProgramFilesDir`, `ProgramFilesDir (x86)`,
     `ProgramW6432Dir`, `CommonFilesDir`, `CommonFilesDir (x86)`, `CommonW6432Dir` of HKLM `...\Windows\CurrentVersion` (64-bit view; a variable that is set while its value is absent is a mismatch,
     a variable that is not set is skipped; case and a trailing backslash do not count). A user can set them in `HKCU\Environment`; they move `FOLDERID_ProgramData` and
     `FOLDERID_PublicDesktop`, and in an elevated process every expansion of `%ProgramFiles%` and its kin, which stage 6's HKLM shells and the machine-wide Run, App Paths and service texts
     rely on (docs/handlers.md, docs/services.md). The check is pure (`env_mismatch`) and tested row by row. Error text starts with `ENV_OVERRIDDEN`;
  3. `FOLDERID_ProgramData` must equal the expanded registry value, must be a plain folder (no reparse point), and `check_parent` passes (below);
  4. `ProgramData\uniinstaller` and `...\<SID>` are created with the SDDL when missing, then `check_dir`: a plain folder, owner Administrators, protected, and **exactly** the expected ACE set (sorted
     comparison, inherit-only and deny ACEs included, so an extra inherit-only ACE is refused). Nobody but administrators can write there, so there is no race after the check.
- `check_parent(ProgramData)`: owner SYSTEM, Administrators or TrustedInstaller; no allow ACE that applies to the folder itself and gives another SID DELETE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER or
  GENERIC_ALL (`PARENT_DANGER = 0x100D0040`). Inherit-only and deny ACEs are not a way in; an ACE type other than allowed or denied is refused.
- Later folders (`operations\<op>\q`) inherit the DACL. Quarantine volume: for protected operations it is the ProgramData volume, so with a profile on another local NTFS drive every profile leftover is a
  no-copy row (deleted for good, no backup; docs/safety.md "Deletion without a copy"); on any other kind of drive it stays `OtherVolume` (`NOT_LOCAL_NTFS`).
  The no-copy delete runs in the helper like any apply (`delete_checked` needs no extra right).

## The location rule (portable copies, roadmap 3p)
`helper::launch` in Elevate mode refuses with `Unavailable{why:"location"}` before any `runas` when the copy is portable (`portable::rule_applies`) and `portable::location(exe)` is not `Private`: another account could change the exe, a folder above it or `portable-data`, or the volume has no permissions (FAT, exFAT) or is a network share. It is recomputed on every grant and `runas` gets the canonical exe path. It closes only the window between the genuine GUI's start and its `runas` and the use of a genuine copy for grants in a place others can change; it does not undo a replaced exe or cover "Run as administrator". There is deliberately no check in `run_main` or `store::open_system` (the elevated process is already whatever the file was; a check would break `uni-lab helper-serve`). **Invariant:** the helper reads nothing from the portable folder except its own image; it reads only the protected store. Details, the judgement table and the measurements: docs/portable.md.

## Plan binding
`ops::apply_seen(env, op_id, plan_ms, ids)` and `ops::apply_lifting(env, op_id, plan_ms, ids, unblock)` are refused with `PLAN_CHANGED` unless the stored plan's `created_ms == plan_ms`; `scan_leftovers` always makes `created_ms` strictly larger than the plan it
replaces (`max(now, old + 1)`). The GUI passes `planMs` (`state.op.plan.createdMs`) from `applySelected` and `retry`. A replayed apply touches no final item (the existing rule). Nothing needs signing: the
store keeps the plan itself. `close_and_retry` keeps `apply` (no binding, and no explicit lift list; a lift an earlier accepted apply of the same plan recorded is kept, see docs/safety.md "Lifting a block by hand"). The CLI's `apply` uses `apply_seen` with the `planMs` of its token file (docs/cli.md).

## The helper (slice 1b)
- **Second client.** The CLI (`uni.exe`, docs/cli.md) is a client too: `--elevate` starts `uniinstaller.exe --helper` from its own folder through `helper::launch(exe, own, version)` (in the core, shared with the window; the caller passes the app version, a helper of another version is refused by `accept_version`). An elevated `uni.exe` needs no helper on the protected store.
- **What.** `uniinstaller.exe --helper --pipe <name> --nonce <64 hex> --client-sid <SID> [--sandbox <root>]`. `main()` dispatches it before Tauri builds anything. The GUI never elevates itself:
  "Выдать права администратора" (`helper_start`) calls `elevation::run_elevated(current exe, args)`, which a debug build refuses (`DEBUG_NO_ELEVATION`). In sandbox mode (`UNIINSTALLER_SANDBOX`) it spawns the
  same exe as a NON-elevated child with `--sandbox <root>` instead: that is how debug builds, tests and agents exercise the whole flow. "Вернуть обычные права" (`helper_stop`) drops the connection and the
  helper exits; so does closing the window. There is no idle timeout. `start_mode(debug, sandbox, elevated)` is a pure decision (`start_mode_table`): elevated -> unavailable (`elevated`), debug and no
  sandbox -> unavailable (`debug`), sandbox -> spawn, otherwise elevate.
- **What runs where.** In the helper (elevated): begin and forced begin (so the record is protected from the start), recording the native result, scan (it reads admin-only service `Security` keys), apply,
  holders and close-retry (it sees elevated holders), remind, restore, purge (docs/backups.md), and, when the client leaves cleanly, the retention sweep of the protected store (`helper::sweep_at_end`, not a request). The settings of the backups (`SetBackupSettings`) are written to the protected store by the helper; an elevated GUI writes only the protected file and never the user store's, and its sweep reads the user store's file as the safer-of-two merge (it can only keep backups longer). An elevated GUI also deletes the protected store's backups older than the period in the settings (90 days by default) at its start, unless another process of the exe runs (docs/backups.md "Retention"); the helper is not involved. In the GUI: list, describe, preview, export, tracing, history (both stores) and **the native uninstaller**, unelevated (Windows
  prompts itself if its manifest needs admin): `UninstallString` comes from the registry and HKCU entries are user-writable, so running it in the helper would let any same-user process run its own program
  elevated. The GUI runs the launch the helper recorded (`ops::run_launch`), then reports the result (`Native` -> `ops::record_native`). If the connection is lost meanwhile, `pending` keeps the run and the
  next grant sends it first.
- **Pipe.** `\\.\pipe\uniinstaller-helper-<32 hex>`, new per start. Byte mode, frames are a `u32` LE length plus JSON (`MAX_REQUEST` 4 MB, `MAX_REPLY` 64 MB). Server: `FILE_FLAG_FIRST_PIPE_INSTANCE`,
  `PIPE_REJECT_REMOTE_CLIENTS`, one instance, DACL `D:P(A;;GA;;;SY)(A;;0x12019b;;;<own SID>)` (read and write of data and attributes, no `FILE_CREATE_PIPE_INSTANCE`; no integrity label, so a medium client
  may write to a high-integrity helper: measured in the lab, below).
- **Authentication.** The first frame must be `Hello{proto, nonce}`: protocol version, the nonce (constant time, `nonce_eq`), and the client's process (`GetNamedPipeClientProcessId` -> its token) must be the
  same SID in the same session (`check_client`). Only then is the connection "connected" (the flag the 60 s watchdog reads) and `rm::also_ours(client pid)` set, so the GUI's own windows are never offered
  for closing. The client checks the server too: it opens at `SECURITY_IDENTIFICATION` and `GetNamedPipeServerProcessId` must equal the pid it started. A request before `Hello`, a wrong nonce or version, a
  second `Hello`, a garbled or oversized frame or an unknown request ends the session; a logic error (`Reply::Error`) keeps it. Without a valid `Hello` the helper exits with `NO_CLIENT` after 60 s.
  The helper accepts one connection and exits when it ends.
- **Protocol.** 12 requests: `Hello`, `Begin{appId, hiddenOk}`, `BeginForced{picked, name, publisher, uninstaller}`, `Native{opId, run}`, `Scan`, `Apply{opId, planMs, ids}`, `Holders`, `CloseRetry{opId, pids}`,
  `Remind{opId, on}`, `Restore`, `RestoreItems{opId, items: [{id, atMs}]}`, `Purge{opId}`, `SetBackupSettings{seenMs, autoDelete, days, confirmed}` (reply `Settings{backups}`; the helper writes only the protected store's `settings.json`, a switch and a period of 7 to 3650 days, everything checked in `settings::set`, docs/backups.md "Settings file"; additive, `PROTO` stays 1). Ids plus one picked path (`force::check` re-checks it inside the helper). `deny_unknown_fields`: no path, key, command, quarantine path or backup can ride along. `Apply` is bound to
  the shown plan (above). `RestoreItems` is bound to the records as shown: the helper's own `restore_items` refuses the call when any stored `at_ms` differs (`RESTORE_CHANGED`), when an item is not in the
  operation or has no backup, or when a needed folder or key is left out; it is additive, so `PROTO` stays 1 (docs/restore.md). Every request that changes an operation takes the per-operation lock first and answers
  `OP_BUSY` after 2 s (a session continues after it). `CloseRetry` needs the `Holders` answer this session gave (`ops::confirmed_holders`: the PIDs confirmed must equal the PIDs shown). `Begin` refuses the program the client lives in.
  The helper reads only the protected store: an id of the user store gives `Reply::Error`. Replies: `Hello`, `Op`, `Holders`, `Closed`, `Error`.
- **Exit codes.** 0 ok, 1 error, 2 refused (bad arguments, or a debug build without `--sandbox`, or not elevated), 3 other account, 4 protected folder bad, 5 no client, 6 environment variables overridden.
- **GUI states** (`helper-state` event, `HelperState`): `unavailable{why}`, `off`, `starting`, `on{version}`, `refused` (UAC declined), `otherAccount` (exit 3: a standard user typed an administrator's
  password; the helper accepts only its own account's SID, so the fallback is "Запуск от имени администратора" for the whole GUI), `storeBad{path}` (exit 4), `lost` (the connection broke; a new grant
  continues), `failed{error}` (`environment` for exit 6). `update_install` is refused while rights are granted.
- **End-of-session sweep (threat model).** It adds nothing over `Purge`: no input at all, the same eligibility rule and settings as the start-up sweep, the same per-operation file lock, and it only runs when the client left cleanly and no other instance runs; a hijacked connection that closes the pipe can at most make the helper delete what is already past the period (the same set `Purge {opId}` may delete on request).
- **Threat model.** It defends against: a folder or link swapped into the path between the checks and a move, a restore or a folder removal (they act on handles: the object is checked by id, the
- **Lifting a block** (docs/safety.md "Lifting a block by hand", roadmap simplify-review S3): `Apply{opId, planMs, ids, unblock}`; `unblock` is additive (`serde(default, skip_serializing_if = Vec::is_empty)`, absent from older clients, `deny_unknown_fields` still refuses any other field, `PROTO` stays 1). At most 1000 ids of at most 2048 characters (`UNBLOCK_TOO_MANY`); an id that is not also in `ids` is ignored; only an ordinary or forced removal takes a list (`UNBLOCK_KIND` for startup, browser, package and provision operations). The helper binds a lift to the stored plan like every apply, judges it with the core's rules (the never-lifted list, the live blocks against the shown ones, the identity read at apply) and refuses what may never be lifted. **Threat-model line:** a hijacked connection (same-user code that reads the GUI's memory, or an HKCU write) can now have a row the scan blocked removed as administrator, up to almost any folder or key of the plan; the bounds are the plan binding (only rows of a plan the helper itself stored), the operation kinds above, the cap, `force::check` and `forced_in_scope` for forced removals, and the never-lifted list (no `NonCanonicalPath` or `OtherVolume` row, none of Uniinstaller's own files, no changed object). Every lifted item is backed up the same way and restorable.
- **Startup manager** (docs/startup.md, roadmap 3c): three additive requests, `StartupList{}` (reply `Startup{list}`, machine rows), `StartupSet{id, seen, on}` (reply `StartupSet{set}`) and `BeginStartup{items: [{id, seen}]}` (reply `Op`; apply and restore are the existing requests). The helper reads each entry itself, compares the 64-hex `seen` (or `seenDelete`), recomputes the blocks, refuses a user-scope id (`STARTUP_SCOPE`) and enables a service only from our newest `Done` journal record with the same `ImagePath`. A hijacked connection can switch same-user-visible machine entries off and on and delete entries whose file is gone (backed up); it cannot run a program, choose a registry path, a service or task name that is not in the live list, or write other data. Each change is journalled in the helper's store.
- **Restore point** (docs/restore-point.md, roadmap 3h): `RestorePoint{appIds}` (reply `Point{point}`; ids only, 1 to 1000 ids of 1 to 512 characters, `deny_unknown_fields`, additive, `PROTO` stays 1) makes a Windows restore point through `SRSetRestorePointW`; the session keeps the answer and `Begin` attaches it to the operation of a listed program (`Operation.restorePoint`, display only). Before any snapshot the helper checks that every id is a program `ops::describe` knows, that none is Uniinstaller itself and that one is not a Store package; a process-wide rate limit gives at most one real point per 10 minutes. **Process-wide COM security:** `run_main` starts the thread `com-keeper` first (both modes): `CoInitializeEx(MTA)` and `CoInitializeSecurity` with an absolute SD that lets LocalService, NetworkService, the principal itself, SYSTEM and Administrators call back (Microsoft's SDDL for SRSetRestorePoint; `PKT_PRIVACY`, `IDENTIFY`, `EOAC_DISABLE_AAA | EOAC_NO_CUSTOM_MARSHAL`); it exposes no COM object of its own. The HRESULT is kept and shown as `comCode` on every point. The main thread's STA (WMI firewall, shell links, task scheduler) is not touched. Threat-model line: a hijacked connection can create restore points (at most one per 10 minutes per helper, only for listed programs), which may make Windows delete the oldest shadow copies of the volume, that is older restore points and the "Previous Versions" of files; same-user code that elevates itself can do that anyway.
  destination folder by its final path, and the rename is relative to that folder's handle); elevated actions driven by tampered user files (the helper never reads the user store, traces or plans; restore recreates only what the helper itself removed,
  payloads and backups come from the admin-only store); arbitrary elevated commands (no command line, registry key, service name or path is accepted; targets come from the helper's own scan of the live
  system and every hard block is recomputed at apply); untrusted text rendered elevated (no WebView, dialog, Explorer launch or updater runs elevated); other users (pipe DACL, per-SID folders, remote
  clients and other sessions refused); low-integrity and AppContainer code; pipe squatting and spoofed servers (first instance, server pid, identification QoS). It does **not** defend against active
  same-user malware on an Admin Approval Mode account (UAC is not a boundary, on this machine elevation is silent, such code can elevate itself, replace the per-user exe or read the nonce from the GUI's
  memory). A hijacked connection can: start operations for listed programs, report a fake native result, scan, move into quarantine or back up and delete any candidate the helper's own scan
  offered without a hard block (including what `BeginForced` and `force::check` accepted) and then, with `Purge`, delete those backups, so whatever that scan offered can be
  removed for good, stop and delete non-Windows services and tasks that reference a gone program's folder (backed up), delete the user's own and machine-wide file-type keys the scan offered (command shells, protocol and ProgID keys, extension keys or their default values, docs/protocols.md; backed up), delete the `Software\Microsoft\<product>` key of an allow-list product (docs/safety.md) and usage-trace values (docs/usage-traces.md; backed up), remove firewall rules of a gone program's folder by id and, at restore, create again only the rules the helper removed, from the protected store's backup, only for an `App` inside the operation's confirmed folder (docs/firewall.md), close window programs that hold an operation's locked files, restore, delete the backup of an operation of the protected store (`ops::purge`: only that operation's own `q` folder, found by its id), and turn automatic deletion of the protected store's backups on or shorten its period down to 7 days (`SetBackupSettings`: strictly weaker than `Purge`, which deletes a chosen backup now).
  It cannot run any program elevated, write chosen data (the one exception is the protected store's backup settings: two bounded fields, a switch and a period of 7 to 3650 days), create services or tasks, read other users' stores or touch the user store.
- HKCU and the user profile shape what the elevated scan sees (Uninstall entries, Shell Folders, `%VAR%`), as they do today; hard blocks still apply. An elevated scan reads HKCU too, so HKCU text can only add blocks to a handler shell or choose the program folder it is judged against (docs/handlers.md). A known folder that a same-user `User Shell Folders` write redirects into another user's profile is now `ProtectedPath` (that profile is a protected tree), so the elevated apply cannot remove it. `HKCU\Environment` overrides of system variables make the
  helper refuse (`ENVIRONMENT`, text `helperEnv`).

## Debug builds and tests
- `elevation::run_elevated` (the only place that asks Windows for rights; `relaunch_elevated` and `restart_as_admin` are gone) returns `DEBUG_NO_ELEVATION` in a debug build before it touches the API. The
  unit test uses a missing exe, so a broken guard fails with "file not found" instead of elevating.
- `helper::run_main` refuses (exit 2) in a debug build without `--sandbox`, so `--helper` can never serve the real system from a debug build; the sandbox helper is a non-elevated child. Pipe tests use a fresh
  pipe name per test and a fixture protected store (`<root>\pstore`).
- No test elevates, creates anything under the real `%ProgramData%` or `%ProgramFiles%`, or shows UAC. Store tests use their own temp folders; `real_system_store_env` is read-only
  (`cargo test -p uni-core --test real_system real_system_store_env -- --ignored --nocapture`).
- **Never press "Выдать права администратора" (or run a release build's `--helper`) on this machine from an agent: it elevates without a prompt.** An agent grants rights only in sandbox mode.

## Measured, Lab, Manual checks

Moved to `docs/elevation-checks.md`: "Measured on the owner's machine", "Lab (store probe from a standard user's token)" with its results and "Helper restore", and "Manual checks by the owner".

## Shortcuts (each is also a `// shortcut:` comment)
1. **Trust root** (`elevation.rs`): the per-user install folder; upgrade to a per-machine install with Authenticode.
2. **Environment check** (`store.rs`): the six variables above and the six Program Files names; the per-user names (`USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`) are not checked because folder
   redirection moves them legitimately, and machine-wide text is judged without them (`expand.rs`). Widen it if a measurement shows another variable moving a known folder.
3. **0.3.x elevated backups** (`ops.rs`): user-store operations are read-only when elevated, so admin-only items of operations made with 0.3.x's elevated GUI can be restored only by copying from `q` by hand.
   Remove the note after 1.0.
4. **Operations started without rights** (`ops.rs`): they cannot be continued with rights; use forced removal. Upgrade: an adopt step that rescans.
5. **Traces** (`ops.rs`): an elevated process uses only journals in the protected store; journals made without rights are not used. Upgrade: tracing through the helper.
6. **Payload ACL** (`ops.rs`): quarantined payloads keep their original ACL; a user-writable payload can be edited inside the store, and an elevated restore or merge would place the edited content where
   the destination has since become admin-only. Upgrade: reset the payload ACL on quarantine, or restore by copy plus inherit.
7. **Readable manifests** (`store.rs`): readable by their user, including HKLM backups and service security descriptors in clear text (extends "Secrets at rest").
8. **Sandbox store** (`store.rs`): `<root>\pstore` has no DACL; the DACL is proven on temp dirs and in the lab.
9. **Quarantine volume** (`scan.rs`): see above.
10. **Rights probe** (`paths.rs`, `scan.rs`): one DELETE open per offered path outside the profile, so an oplock may break for that instant (as `rm.rs` does when it moves the file); a Controlled folder access folder added outside the profile could make a preview raise a toast and mark the row falsely. Upgrade: a query-only access check; check on a machine with the feature on (docs/manual-checks.md).
10. **Folder creation on restore** (`paths.rs`): moves, restores and empty-folder removal work on checked handles; missing parent folders and removed empty folders are still created by path, so a swap
    can make a restore create empty folders elsewhere (nothing is moved into them). Upgrade: create each level relative to a checked parent handle. **Closed for junctions made without rights**: the helper
    runs with RedirectionGuard (docs/redirection-guard.md), so a restore whose parent chain starts behind such a junction fails with `REDIRECTED_DETAIL` and creates nothing (`tests/guard.rs`). It still holds for links an administrator made and
    for a folder swapped for a plain folder.
11. **Owner of files**: not checked (covered by the OWNER RIGHTS ACE).
12. **Another admin account**: elevating with a different account gives that account its own stores and its history looks empty (`env.rs`).
13. **Helper, same account only** (`helper.rs` `run_main`): exit 3 when the SID differs. Upgrade: map HKCU to `HKEY_USERS\<SID>` and resolve known folders through the client token.
14. **Helper, same-user code** (`helper.rs`): a connected helper can be driven by same-user code that reads the GUI's memory or elevates itself; bounded by the threat model, no upgrade under Admin Approval Mode.
    A lift (`Apply.unblock`) needs no fresh UAC consent: a hijacked connection can have a blocked row of a stored plan removed as administrator (bounded as in "Lifting a block" above); upgrade: ask once per apply on a secure desktop if accounts that use password UAC matter (`// shortcut:` at `Request::Apply`).
15. **Lost `pending` native result** (`main.rs`): if the app closes before a new grant, the operation stays Running; use forced removal.
16. **Client-exe protected tree** (`helper.rs`): comes from the pipe client's image path, no signature check (releases are unsigned). Upgrade: Authenticode.
17. **One client per helper** (`rm.rs`, `helper.rs`): `rm::also_ours` is process-wide; a second GUI starts a second helper on the same store. Two helpers (or a helper and a GUI) on one store are serialised per operation by
    `ops::lock_op` (docs/architecture.md "Storage"); the retention sweep still checks for another instance of the exe (the helper's end-of-session sweep counts itself, its client and their child processes as own).
18. **No idle timeout** (`helper.rs`): the helper ends with the connection, or 60 s after start without a valid `Hello`.
19. **Same exe, no separate crate** (`main.rs`): the helper links the whole GUI binary. Upgrade: a `uni-helper` crate with a sidecar.
20. **Uninstallers that need admin but do not ask** run unelevated unless the whole GUI runs as administrator ("Запуск от имени администратора"); the per-machine card strip names that fallback.
21. **Restore point** (docs/restore-point.md, `restore_point.rs`): END right after BEGIN; the rate limit and the in-flight flag are per process; the wait is bounded at 10 minutes but creation cannot be cancelled; the elevated GUI sets no COM security (only the helper does). One `// shortcut:` each.

22. **RedirectionGuard** (docs/redirection-guard.md, one `// shortcut:` each): (1) on a build without the policy the helper runs without it and nothing tells the user; upgrade: report the state in `Hello`. (2) A GUI started "Run as administrator" applies and restores without the guard (its children, the uninstallers, would inherit it); upgrade: route an elevated window's destructive requests through the helper. (3) `close_and_retry` does not restart the programs it closed in a guarded or elevated process; upgrade: let the GUI reopen them unelevated.

## Rows that need rights
A row needs the store's rights when its target is a service, task, firewall rule or an HKLM or policy registry record (`needsRights` in `ui/app.js`, `select::needs_rights`), or when
the scan found that the process cannot delete the path (`Candidate.needs_rights`). The probe is `paths::delete_denied`: the apply's own open (`open_object`: `DELETE |
READ_ATTRIBUTES`, share 7, the object itself, a link as the link) refused with error 5; any other error is "not denied". It runs in `scan::make`, not in `evaluate` (which the
apply runs again), only for a `Target::Path` with no `NonCanonicalPath` or `OtherVolume` block (a row blocked for another reason is probed too, because the user may lift it) and only outside the current user's profile (the user's own files stay deletable by the user, and Defender's Controlled
folder access guards Documents, Desktop and Pictures there). It opens and closes; it never deletes, moves or changes anything. It runs in the process and token that will apply: the window for a
user-store operation, the helper for a protected one. Not verified: whether the helper enables the backup and restore privileges; if it does, its probe answers "not denied" wherever the privileged open would succeed, which is again the apply's answer. Without rights the window shows the pill, does not tick the row, does
not retry it, and the strip names "файлы в защищённых папках"; the CLI drops it from the default (docs/cli.md). `selected`, tier and blocks are not changed. Tests: `paths.rs`
`delete_denied_agrees_with_the_move` (four fixtures: the probe equals "the move fails with error 5"), `tests/scan.rs` `a_path_this_process_cannot_delete_needs_rights`, the
harness self-test `rightsfile`.

## Package-manager tools (roadmap 3i)
The helper never runs a tool and gains no request for it: the GUI runs Scoop, Chocolatey and winget itself and reports `Native` with `NativeRun.tool`. winget never runs in an elevated process (its alias folder is user-writable); machine Chocolatey runs only in a GUI started as administrator on a root that passes `admin_only`; global Scoop never runs (docs/package-managers.md).

## RedirectionGuard
The helper turns on RedirectionGuard as its first statement (roadmap 9, `docs/redirection-guard.md`): junctions made without administrator rights are refused (error 448), so a swapped-in link cannot redirect an elevated read or write. The GUI never does (its children would inherit it).

## Not done
No Program Files copy of the helper and no per-machine install (the trust root stays the per-user exe), no install traces in helper operations, no adoption of operations made without rights (the one-click route is "remove by path" with the install folder prefilled, docs/force.md), no NSIS hook that removes
the store, no ETW or job objects in the helper. The UAC prompt, consent, a declined prompt, Admin Approval Mode split tokens, other accounts and sessions and the real `runas` start are
not exercised by the lab (the guest has UAC off); they are the owner's manual checks above.

- Package requests (docs/store-apps.md, "The operation (S5)"): `RemovePackage`, `Reconcile`, `Reinstall` carry an operation id and a flag only; `Native` refuses a package operation, so the helper never records a result it did not produce.
- Provisioned packages (docs/provisioned.md): `ProvisionInfo { appId }` (reply `Reply::Provision`, with the names of the users who have the package, never stored), `Deprovision { appId, fullName, hiddenOk, lossOk }` and `Reprovision { opId }` (reply `Op`); `Reconcile` dispatches by operation kind. `PROTO` stays 1. `appId` is 1 to 512 characters with the `msix:` prefix; the helper reads the live entry itself, recomputes every block and binds to the full name. Threat model: a hijacked connection can stop Windows from installing a listed, non-blocked provisioned package for new users (existing users keep it; with `lossOk` Windows may delete the files of a package nobody uses) and can provision again a family one of the helper's own operations deprovisioned (Windows may then re-offer it to users who removed it). It cannot provision an arbitrary package, remove any user's installation or touch another user's profile itself.

## Browser extension entries (roadmap 3d)
The request `BeginBrowser { items }` is additive (`PROTO` stays 1, `deny_unknown_fields`). It takes 1 to 200 `SeenEntry` of browser registry entries; each is read again by the helper and must be in a place that needs administrator rights (HKLM, and every policy root, HKCU's included), else `BROWSER_SCOPE`: a user's own key is the client's to delete. The blocks are recomputed in the helper (`scan::evaluate`, manager mode), no profile file is read, and apply and restore are the existing requests. Test: `tests/helper.rs` `begin_browser_through_the_pipe_takes_machine_places_only`.

Note (roadmap 6b): the signature worker's token (`worker_token`: Low, filtered) is also the base of its AppContainer; `elevation.rs` reads a token's container state back (`token_app_container`, `process_app_container_sid`) for the hello check and tests. docs/signatures.md.
