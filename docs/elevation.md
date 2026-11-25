# Elevation and the protected store

Stage 2, feature 5, slice 1a. Slice 1b (a narrow elevated helper that replaces the restart) builds on this and is not done yet.

## Rule
**An elevated process changes the system only through the protected store; user-store operations are read-only there.**
- The protected store is `<ProgramData>\uniinstaller\<user SID>`, created with an exact admin-only DACL (below). The sandbox stand-in is `<sandbox root>\pstore`, without a DACL.
- `ops::elevated_store_ok(sandbox, protected, elevated) = sandbox || protected || !elevated` is the whole rule. `ops::store_guard(env)` applies it, and `ops::guard(env)` (the debug rule first, then
  the store rule) is the first line of `begin`, `begin_forced`, `run_native`, `apply`, `apply_seen`, `close_and_retry`, `restore` and `trace::install`. `scan_leftovers`, `remind_after_reboot`
  and `lock_holders` call `store_guard` only (they run in debug builds on the real system, as before).
- `Env.protected` is set only by `store::open`. `Env::system()` and `Env::sandbox()` never set it, so an elevated process that has not opened the store is refused everywhere.
- The GUI (`src-tauri/src/main.rs`, `stores()`): an elevated process on the real system opens the store and uses it as its own store; the user store becomes the "other" store (read only). A process
  without rights keeps the user store and reads the protected store through `store::reader` (creates nothing) so that History lists operations made with rights. `route()` sends every command to the
  store that holds the operation; a protected operation without rights ends in `NEEDS_ADMIN`, an operation of the user store in an elevated process is refused by the core with `ELEVATED_USER_STORE`.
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
     `ProgramData` and `Public` values of HKLM `...\Windows NT\CurrentVersion\ProfileList` (REG_EXPAND_SZ, `%SystemDrive%` expanded). A user can set them in `HKCU\Environment` and they move
     `FOLDERID_ProgramData` and `FOLDERID_PublicDesktop`; the check is pure (`env_mismatch`) and tested row by row. Error text starts with `ENV_OVERRIDDEN`;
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

## Debug builds and tests
- `elevation::run_elevated` and `relaunch_elevated` go through one function, `shell_runas`, which returns `DEBUG_NO_ELEVATION` in a debug build before it touches the API. The unit test uses a missing
  exe, so a broken guard fails with "file not found" instead of elevating.
- No test elevates, creates anything under the real `%ProgramData%` or `%ProgramFiles%`, or shows UAC. Store tests use their own temp folders; `real_system_store_env` is read-only
  (`cargo test -p uni-core --test real_system real_system_store_env -- --ignored --nocapture`).
- **Never press "Перезапустить от имени администратора" in a release build on this machine: it elevates without a prompt.**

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
  in the user store, so after this slice it can be restored only without rights, which fails for those items. Until the helper (slice 1b) exists, to get it back restore it with 0.3.0 first, or copy
  from its `q` folder by hand as administrator. The other operation is empty (`awaitingReview`).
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
  manifest readable). SAFER "Basic User" keeps the guest's elevated flag; see docs/bugs.md. Second attempt, an in-process token without `LUA_TOKEN` (run 20261125-061235): `integrity` 8192, `adminEnabled` false, but
  `elevated` still true, ERROR again.
- **Final probe** (`LUA_TOKEN`; run 20261125-061335 `nsis-machine-svc` alone: PASS; full run 20261125-061421, 15 scenarios, every row equal to 20261119-233732 and 20261125-053514, `nsis-machine-svc` PASS):
  `elevated` false, `adminEnabled` false, `integrity` 8192, `rootWritable`, `userDirWritable`, `manifestWritable`, `manifestDacWritable` all false, `manifestReadable` true, `manifestOwner` `S-1-5-32-544`, `error` null.
- What it still does not prove: UAC (the guest has it off: no prompt, no consent, no split token from a real logon), a real standard-user account (a restricted copy of an administrator's token is not the same as a
  token from a logon of a user who was never an administrator: group memberships and the profile differ), and another session or account.
- `uni-lab check` on the host (`target\lab\build\uni-lab.exe check`): exit 2, "not a Windows Sandbox guest".

## Manual checks by the owner (1a, release build, nothing destructive)
1. "Перезапустить от имени администратора": no prompt appears on this machine.
2. `icacls C:\ProgramData\uniinstaller` and `...\<SID>`: SY F, BA F, OWNER RIGHTS RX, and your SID RX only on `<SID>`.
3. The popover shows the protected folder ("Защищённая папка").
4. History lists the OneDrive operation with the strip that says it was made without rights; "Восстановить всё" there is refused with the Russian error.
5. Close the app.

## Shortcuts (each is also a `// shortcut:` comment)
1. **Trust root** (`elevation.rs`): the per-user install folder; upgrade to a per-machine install with Authenticode.
2. **Environment check** (`store.rs`): only the six variables above; widen it if a measurement shows another variable moving a known folder.
3. **0.3.x elevated backups** (`ops.rs`): user-store operations are read-only when elevated, so admin-only items of operations made with 0.3.x's elevated GUI can be restored only by copying from `q` by hand.
   Remove the note after 1.0.
4. **Operations started without rights** (`ops.rs`): they cannot be continued with rights; use forced removal. Upgrade: an adopt step that rescans.
5. **Traces** (`ops.rs`): an elevated process uses only journals in the protected store; journals made without rights are not used. Upgrade: tracing through the helper.
6. **Payload ACL** (`ops.rs`): quarantined payloads keep their original ACL; a user-writable payload can be edited inside the store, and an elevated restore or merge would place the edited content where
   the destination has since become admin-only. Upgrade: reset the payload ACL on quarantine, or restore by copy plus inherit.
7. **Readable manifests** (`store.rs`): readable by their user, including HKLM backups and service security descriptors in clear text (extends "Secrets at rest").
8. **Sandbox store** (`store.rs`): `<root>\pstore` has no DACL; the DACL is proven on temp dirs and in the lab.
9. **Quarantine volume** (`scan.rs`): see above.
10. **Path-based moves** (`paths.rs`): a TOCTOU window in user-writable folders. Upgrade: a handle-based rename after a file-id check.
11. **Owner of files**: not checked (covered by the OWNER RIGHTS ACE).
12. **Another admin account**: elevating with a different account gives that account its own stores and its history looks empty (`env.rs`).

## Not in 1a
`helper.rs`, the pipe, the grant flow and removing the restart button: slice 1b. The UAC prompt, consent, a declined prompt, Admin Approval Mode split tokens, other accounts and the GUI are not exercised
by the lab (the guest has UAC off).
