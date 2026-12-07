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
- Later folders (`operations\<op>\q`) inherit the DACL. Quarantine volume: for protected operations it is the ProgramData volume, so with a profile on another drive every profile leftover is
  `OtherVolume` ("not this machine", the existing shortcut).

## Plan binding
`ops::apply_seen(env, op_id, plan_ms, ids)` is refused with `PLAN_CHANGED` unless the stored plan's `created_ms == plan_ms`; `scan_leftovers` always makes `created_ms` strictly larger than the plan it
replaces (`max(now, old + 1)`). The GUI passes `planMs` (`state.op.plan.createdMs`) from `applySelected` and `retry`. A replayed apply touches no final item (the existing rule). Nothing needs signing: the
store keeps the plan itself. `close_and_retry` and the CLI keep `apply` (no binding).

## The helper (slice 1b)
- **What.** `uniinstaller.exe --helper --pipe <name> --nonce <64 hex> --client-sid <SID> [--sandbox <root>]`. `main()` dispatches it before Tauri builds anything. The GUI never elevates itself:
  "Выдать права администратора" (`helper_start`) calls `elevation::run_elevated(current exe, args)`, which a debug build refuses (`DEBUG_NO_ELEVATION`). In sandbox mode (`UNIINSTALLER_SANDBOX`) it spawns the
  same exe as a NON-elevated child with `--sandbox <root>` instead: that is how debug builds, tests and agents exercise the whole flow. "Вернуть обычные права" (`helper_stop`) drops the connection and the
  helper exits; so does closing the window. There is no idle timeout. `start_mode(debug, sandbox, elevated)` is a pure decision (`start_mode_table`): elevated -> unavailable (`elevated`), debug and no
  sandbox -> unavailable (`debug`), sandbox -> spawn, otherwise elevate.
- **What runs where.** In the helper (elevated): begin and forced begin (so the record is protected from the start), recording the native result, scan (it reads admin-only service `Security` keys), apply,
  holders and close-retry (it sees elevated holders), remind, restore, purge (docs/backups.md). An elevated GUI also deletes the protected store's backups older than 90 days at its start, unless another process of the exe runs (docs/backups.md "Retention"); the helper is not involved. In the GUI: list, describe, preview, export, tracing, history (both stores) and **the native uninstaller**, unelevated (Windows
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
  `Remind{opId, on}`, `Restore`, `RestoreItems{opId, items: [{id, atMs}]}`, `Purge{opId}`. Ids plus one picked path (`force::check` re-checks it inside the helper). `deny_unknown_fields`: no path, key, command, quarantine path or backup can ride along. `Apply` is bound to
  the shown plan (above). `RestoreItems` is bound to the records as shown: the helper's own `restore_items` refuses the call when any stored `at_ms` differs (`RESTORE_CHANGED`), when an item is not in the
  operation or has no backup, or when a needed folder or key is left out; it is additive, so `PROTO` stays 1 (docs/restore.md). Every request that changes an operation takes the per-operation lock first and answers
  `OP_BUSY` after 2 s (a session continues after it). `CloseRetry` needs the `Holders` answer this session gave (`ops::confirmed_holders`: the PIDs confirmed must equal the PIDs shown). `Begin` refuses the program the client lives in.
  The helper reads only the protected store: an id of the user store gives `Reply::Error`. Replies: `Hello`, `Op`, `Holders`, `Closed`, `Error`.
- **Exit codes.** 0 ok, 1 error, 2 refused (bad arguments, or a debug build without `--sandbox`, or not elevated), 3 other account, 4 protected folder bad, 5 no client, 6 environment variables overridden.
- **GUI states** (`helper-state` event, `HelperState`): `unavailable{why}`, `off`, `starting`, `on{version}`, `refused` (UAC declined), `otherAccount` (exit 3: a standard user typed an administrator's
  password; the helper accepts only its own account's SID, so the fallback is "Запуск от имени администратора" for the whole GUI), `storeBad{path}` (exit 4), `lost` (the connection broke; a new grant
  continues), `failed{error}` (`environment` for exit 6). `update_install` is refused while rights are granted.
- **Threat model.** It defends against: a folder or link swapped into the path between the checks and a move, a restore or a folder removal (they act on handles: the object is checked by id, the
  destination folder by its final path, and the rename is relative to that folder's handle); elevated actions driven by tampered user files (the helper never reads the user store, traces or plans; restore recreates only what the helper itself removed,
  payloads and backups come from the admin-only store); arbitrary elevated commands (no command line, registry key, service name or path is accepted; targets come from the helper's own scan of the live
  system and every hard block is recomputed at apply); untrusted text rendered elevated (no WebView, dialog, Explorer launch or updater runs elevated); other users (pipe DACL, per-SID folders, remote
  clients and other sessions refused); low-integrity and AppContainer code; pipe squatting and spoofed servers (first instance, server pid, identification QoS). It does **not** defend against active
  same-user malware on an Admin Approval Mode account (UAC is not a boundary, on this machine elevation is silent, such code can elevate itself, replace the per-user exe or read the nonce from the GUI's
  memory). A hijacked connection can: start operations for listed programs, report a fake native result, scan, move into quarantine or back up and delete any candidate the helper's own scan
  offered without a hard block (including what `BeginForced` and `force::check` accepted) and then, with `Purge`, delete those backups, so whatever that scan offered can be
  removed for good, stop and delete non-Windows services and tasks that reference a gone program's folder (backed up), delete the user's own file-type command shells whose every command runs a gone file of the program (backed up), close window programs that hold an operation's locked files, restore, delete the backup of an operation of the protected store (`ops::purge`: only that operation's own `q` folder, found by its id).
  It cannot run any program elevated, write chosen data, create services or tasks, read other users' stores or touch the user store.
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

## Measured on the owner's machine (read-only, 2026-11-25)
- Token: `S-1-5-32-544` is "deny only", integrity Medium (`S-1-16-8192`): an administrator in Admin Approval Mode. `EnableLUA=1`, **`ConsentPromptBehaviorAdmin=0`**: elevation is silent, so any `runas`
  from an agent shell is real administrator rights.
- `C:\ProgramData`: owner `S-1-5-18`; DACL `D:PAI(A;OICIIO;GA;;;CO)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)(A;CI;DCLCRPCR;;;BU)`, read back by `real_system_store_env` as 5 ACEs
  (flags `0xb`, `0x3`, `0x3`, `0x3`, `0x2`; the Users mask `0x116` has no delete-child), protected `true`. `check_parent` passes. Any user can create `C:\ProgramData\uniinstaller` first (squatting is real);
  `check_dir` refuses what it did not create.
- ProfileList raw values: `ProgramData = %SystemDrive%\ProgramData`, `Public = %SystemDrive%\Users\Public`; the current environment matches. From a probe: `FOLDERID_ProgramData` follows `%SystemDrive%`,
  `FOLDERID_PublicDesktop` follows `%PUBLIC%`, `FOLDERID_ProgramFiles` does not move (so `ProgramFiles` is not in the check).
- The SDDL readback prints `0x1200a9` and `DCLCRPCR` (normalised aliases), which is why the checks compare ACEs, not SDDL text.
- `C:\ProgramData\uniinstaller` did not exist; the installed release is 0.3.0 at `%LOCALAPPDATA%\Uniinstaller`.
- **Existing operations.** `op-1795118014495` is Microsoft OneDrive (per-machine): 324 items removed with 0.3.0's elevated GUI (321 Program Files paths, 2 service or task items), never restored. It lives
  in the user store, so after this slice it can be restored only without rights, which fails for those items. Even with the helper, an operation of the user store is read-only in an elevated process and the helper
  never reads that store, so to get it back restore it with 0.3.0 first, or copy from its `q` folder by hand as administrator. The other operation is empty (`awaitingReview`).
- Signing: releases carry only the minisign updater signature, no Authenticode, so no signature check of the client or an exe is possible.

## Lab (store probe from a standard user's token)
`nsis-machine-svc` has `"storeProbe": true`. After `s4` the guest runs `uni-lab store-probe <op> <dir>` (a plain `Lab` call, no `runas`). The probe never creates the store and never calls `lab_env`. It builds a
standard user's token from its own: `CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE | LUA_TOKEN` and Administrators deny-only, `DuplicateTokenEx` as an impersonation token, integrity set to Medium (8192); it
never returns a token above the process's own level. It then probes on its own thread under `SetThreadToken`, so every file call runs as that token, reverts, and writes `store-probe.json` (`user`, `sid`,
`elevated`, `adminEnabled`, `integrity` of THAT token, `rootWritable`, `userDirWritable`, `manifestWritable`, `manifestDacWritable` (WRITE_DAC), `manifestReadable`, `manifestOwner`, `error`). Rule 20 (docs/lab.md):
ERROR when the json is missing, has an error, or the token is elevated, has the Administrators group enabled, has no integrity or has integrity 12288 or more; FAIL when any write succeeded or the manifest cannot be read.
Every other scenario passing proves `store::open` accepted the exact DACL in a real ProgramData.

### Lab results (2026-11-25)
- Every scenario ran its whole flow (begin, native, scan, apply, rescan, restore) on the real protected store in the guest's ProgramData, so `store::open` accepted the exact DACL there.
- First attempt, `runas /trustlevel:0x20000` (runs 20261125-053403 and 20261125-053514): the token was `elevated` true, High integrity 12288, Administrators deny-only, so rule 20 was ERROR by design (writes were refused,
  manifest readable). SAFER "Basic User" keeps the guest's elevated flag; see docs/bugs-lab.md. Second attempt, an in-process token without `LUA_TOKEN` (run 20261125-061235): `integrity` 8192, `adminEnabled` false, but
  `elevated` still true, ERROR again.
- **Final probe** (`LUA_TOKEN`; run 20261125-061335 `nsis-machine-svc` alone: PASS; full run 20261125-061421, 15 scenarios, every row equal to 20261119-233732 and 20261125-053514, `nsis-machine-svc` PASS):
  `elevated` false, `adminEnabled` false, `integrity` 8192, `rootWritable`, `userDirWritable`, `manifestWritable`, `manifestDacWritable` all false, `manifestReadable` true, `manifestOwner` `S-1-5-32-544`, `error` null.
- What it still does not prove: UAC (the guest has it off: no prompt, no consent, no split token from a real logon), a real standard-user account (a restricted copy of an administrator's token is not the same as a
  token from a logon of a user who was never an administrator: group memberships and the profile differ), and another session or account.
- `uni-lab check` on the host (`target\lab\build\uni-lab.exe check`): exit 2, "not a Windows Sandbox guest".

### Helper restore (rule 21, `nsis-machine-svc` has `"helper": true`)
Rule 25 (`"restoreItems"`, docs/lab.md): the client first sends `RestoreItems` for the service and the task, then `Restore{op}`. Run 20261204-205835: PASS, only the two items came back with the mixed status, then the rest.
After `s4r` the guest starts `uni-lab helper-serve <pipe> <nonce>` as its elevated administrator (`helper::run_main` in real mode: system environment check, elevated, same SID, `store::open`) and runs
`uni-lab helper-client <pipe> <nonce> <server pid> <op> <dir>` (no `Test-Path` on the pipe: the client retries until the pipe exists). The client does its pipe work on a thread under the same
medium-integrity `LUA_TOKEN` token as the store probe, records that token's `elevated`, `adminEnabled` and `integrity`, connects, says `Hello`, sends `Restore{op}`, and writes the helper's answer as
`op-restore.json` plus `helper-client.json` (`elevated`, `adminEnabled`, `integrity`, `hello` = the helper's version, `error`). Rule 21: ERROR when `helper-client.json` is missing or the client was
elevated, had Administrators enabled or had integrity 12288 or more (checked offline by editing a copy of a run: each gives ERROR); FAIL when the client or the helper (`helper-serve` exit code) failed or
`op-restore.json` is missing; the restore itself is judged by the existing rules (`s5` equals `s3`).
- Run 20261125-065814 (`nsis-machine-svc` alone: PASS) and the full run 20261125-155250 (15 PASS, every row equal to 20261125-061421): the **medium client connected** to the elevated helper and the restore went through it:
  `helper-client.json` = `elevated` false, `adminEnabled` false, `integrity` 8192, `hello` `0.1.0` (the lab binary's version), `error` null; `helper-serve` exited 0; the service and the task came back
  exactly (real SCM and Task Scheduler, from the protected store).
- So the property the owner's machine needs holds: a medium-integrity client of the same user can write to the pipe of a high-integrity helper (the pipe has no explicit integrity label), and a client of
  the same account in the same session is accepted. Not proven: UAC and consent, a real standard-user account or another session (the nonce and the SID check are covered by `tests/helper.rs` with fixtures),
  and the real `runas` start.

## Manual checks by the owner (release build, nothing destructive)
1. (1b) "Выдать права администратора" in the popover: no prompt appears on this machine. Task Manager shows a second `uniinstaller.exe --helper ...` running elevated; the pill says
   ПРАВА АДМИНИСТРАТОРА. "Вернуть обычные права" ends that process, and so does closing the window.
2. (1b) Start the app, press "Выдать права", uninstall a small per-machine program (not Uniinstaller): its operation shows "АДМИНИСТРАТОР" in History. Then `icacls C:\ProgramData\uniinstaller` and
   `icacls C:\ProgramData\uniinstaller\<SID>`: SY F, BA F, OWNER RIGHTS RX, and your SID RX only on `<SID>`.
3. The popover shows the protected folder ("Защищённая папка").
4. History lists the OneDrive operation with the strip that says it was made without rights; "Восстановить всё" there is refused with the Russian error.
5. A standard user who types an administrator's password sees "выданы другой учётной записью" (exit 3) and the fallback text; the whole GUI started with "Запуск от имени администратора" works on that
   account's own protected store.
6. Close the app.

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
10. **Folder creation on restore** (`paths.rs`): moves, restores and empty-folder removal work on checked handles; missing parent folders and removed empty folders are still created by path, so a swap
    can make a restore create empty folders elsewhere (nothing is moved into them). Upgrade: create each level relative to a checked parent handle.
11. **Owner of files**: not checked (covered by the OWNER RIGHTS ACE).
12. **Another admin account**: elevating with a different account gives that account its own stores and its history looks empty (`env.rs`).
13. **Helper, same account only** (`helper.rs` `run_main`): exit 3 when the SID differs. Upgrade: map HKCU to `HKEY_USERS\<SID>` and resolve known folders through the client token.
14. **Helper, same-user code** (`helper.rs`): a connected helper can be driven by same-user code that reads the GUI's memory or elevates itself; bounded by the threat model, no upgrade under Admin Approval Mode.
15. **Lost `pending` native result** (`main.rs`): if the app closes before a new grant, the operation stays Running; use forced removal.
16. **Client-exe protected tree** (`helper.rs`): comes from the pipe client's image path, no signature check (releases are unsigned). Upgrade: Authenticode.
17. **One client per helper** (`rm.rs`, `helper.rs`): `rm::also_ours` is process-wide; a second GUI starts a second helper on the same store. Two helpers (or a helper and a GUI) on one store are serialised per operation by
    `ops::lock_op` (docs/architecture.md "Storage"); the retention sweep still checks for another instance of the exe.
18. **No idle timeout** (`helper.rs`): the helper ends with the connection, or 60 s after start without a valid `Hello`.
19. **Same exe, no separate crate** (`main.rs`): the helper links the whole GUI binary. Upgrade: a `uni-helper` crate with a sidecar.
20. **Uninstallers that need admin but do not ask** run unelevated unless the whole GUI runs as administrator ("Запуск от имени администратора"); the per-machine card strip names that fallback.

## Not done
No Program Files copy of the helper and no per-machine install (the trust root stays the per-user exe), no install traces in helper operations, no adoption of operations made without rights, no NSIS hook that removes
the store, no RedirectionGuard (stage 2b in docs/research.md, not built: owner's decision), no ETW or job objects in the helper. The UAC prompt, consent, a declined prompt, Admin Approval Mode split tokens, other accounts and sessions and the real `runas` start are
not exercised by the lab (the guest has UAC off); they are the owner's manual checks above.

- Package requests (docs/store-apps.md, "The operation (S5)"): `RemovePackage`, `Reconcile`, `Reinstall` carry an operation id and a flag only; `Native` refuses a package operation, so the helper never records a result it did not produce.
